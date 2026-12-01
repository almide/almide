(* Probe, not a gate: the release routines the emitter writes PER TYPE, read as
   one family of trees.

   StructuralRuntime.v has ONE tree for `$dec_flat` (a block with no children):

     if (block < line_end) return;
     rc = load(block) - 1;
     if (rc == -1) trap;
     store(block, rc);
     if (rc == 0) call $free.

   A type whose blocks hold other blocks gets its own routine
   (crates/almide-wasm/src/runtime_alloc.rs: emit_drop_shape, emit_drop_list):
   the same five statements, with the children handed on in front of the free.

     if (rc == 0) { <hand the children on>; call $free }

   What stands between the test and the free differs per type: a field handed
   to a routine, fields handed on under a test of the tag word, the elements of
   a list handed on in a loop. This file reads all of them with ONE decoder into
   ONE small statement language, and proves of EVERY body of the form

     release_body f tail  =  the five statements, with `tail ++ [call f block]`
                             under the last test

   whatever `tail` is:

   - below the floor it does nothing                          (release_below_floor)
   - on a block whose count is 0 it traps, memory as it was    (release_freed_traps)
   - on a shared block it lowers the count and does nothing
     else: the tail is not run                                 (release_shared)
   - on the last reference it writes the count 0, runs the
     tail, and hands the block to f                            (release_unique)

   and of every QUIET tail (no store, no assignment of the count, no return, no
   trap, no call with the block but the clearing of a map's side entry under
   its flag: `quiet_list`):

   - it ends normally, and memory changes ONLY THROUGH THE CALLS it makes: a
     property of memory that every call keeps is kept by the tail
     (quiet_run), and so by the whole unique case up to the free (release_unique_quiet).

   An accepted body's tail also HANDS ON ONLY LOADED WORDS and never calls the
   function it frees through (`hands_list`, read off the tail's text).

   NOT SAID here: what the routines the tail calls do (they are `callsem`, any
   function of the callee's index, its one argument and memory; the clearing
   of a side entry is `sidesem`, as free), which global the flag is, that the
   words handed on are blocks, that a field's offset lies inside the block, or
   that the words handed on are the ones the block's TYPE holds its children
   in, or that each is handed to that child's own routine (a body that reads
   its child 4 bytes further, or hands it to another routine, is a body of the
   family too: the layout is the emitter's, and no record of it is compared),
   that the callee named last is `$free` (the statement a module's file makes
   compares that index with the function whose own bytes decode to
   StructuralRuntime.free_body). Arithmetic is over Z, as in StructuralRuntime.v:
   no wrap at 2^32. A loop is given fuel; the theorems are about runs that end. *)

From AlmideTrust Require Import RuntimeModel.
From AlmideTrust Require StructuralDecode StructuralShipped.
From Stdlib Require Import ZArith List Bool Lia.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE TREES ══════════════════════════════════════════════════════════

   Four locals: 0 the block, 1 the count, 2 a cursor, 3 its end. One global is
   read: the floor. *)

Inductive dexpr : Type :=
  | XC (z : Z)
  | XBlk
  | XTmp
  | XCur
  | XEnd
  | XFloor
  | XAdd (a b : dexpr)
  | XSub (a b : dexpr)
  | XEq (a b : dexpr)
  | XEqz (a : dexpr)
  | XLtU (a b : dexpr)
  | XGeU (a b : dexpr)
  | XLoad (a : dexpr) (off : Z).

Inductive dstmt : Type :=
  | DSetTmp (e : dexpr)
  | DSetCur (e : dexpr)
  | DSetEnd (e : dexpr)
  | DStore (a : dexpr) (off : Z) (v : dexpr)
  | DIf (c : dexpr) (body : list dstmt)
  | DWhile (c : dexpr) (body : list dstmt)   (* block; loop; c; br_if 1; body; br 0; end; end: left when c is not 0 *)
  | DRet
  | DTrap
  | DFree (f : Z)                            (* call f with the block *)
  | DCall (k : Z) (arg : dexpr)              (* call k with one other value *)
  | DSide (g k : Z).                         (* global.get g; if; call k with the block and 0; drop; end:
                                                a map's entry in the index side table is cleared (emit_drop_map_spine) *)

Section Run.

Variables blk floor : Z.
(* what a call does to memory: the callee's index, its argument, memory *)
Variable callsem : Z -> Z -> Mem -> Mem.
(* a global's value, and what the clearing of a side entry does to memory: the
   callee's index, the block, memory *)
Variable glob : Z -> Z.
Variable sidesem : Z -> Z -> Mem -> Mem.

Record DS := mkDS { dtmp : Z; dcur : Z; dend : Z; dmem : Mem }.

Fixpoint xev (e : dexpr) (s : DS) : Z :=
  match e with
  | XC z => z
  | XBlk => blk
  | XTmp => dtmp s
  | XCur => dcur s
  | XEnd => dend s
  | XFloor => floor
  | XAdd a b => xev a s + xev b s
  | XSub a b => xev a s - xev b s
  | XEq a b => if xev a s =? xev b s then 1 else 0
  | XEqz a => if xev a s =? 0 then 1 else 0
  | XLtU a b => if xev a s <? xev b s then 1 else 0
  | XGeU a b => if xev a s >=? xev b s then 1 else 0
  | XLoad a off => dmem s (xev a s + off)
  end.

Inductive out : Type := ONorm | ORet | OTrap.

(* Each statement costs one unit of fuel; a loop's next round is one more. *)
Fixpoint drun (fuel : nat) (ss : list dstmt) (s : DS) : option (out * DS) :=
  match fuel with
  | O => None
  | S f =>
      match ss with
      | [] => Some (ONorm, s)
      | st :: rest =>
          match st with
          | DSetTmp e => drun f rest (mkDS (xev e s) (dcur s) (dend s) (dmem s))
          | DSetCur e => drun f rest (mkDS (dtmp s) (xev e s) (dend s) (dmem s))
          | DSetEnd e => drun f rest (mkDS (dtmp s) (dcur s) (xev e s) (dmem s))
          | DStore a off v =>
              drun f rest (mkDS (dtmp s) (dcur s) (dend s) (upd (dmem s) (xev a s + off) (xev v s)))
          | DIf c b =>
              if xev c s =? 0 then drun f rest s
              else match drun f b s with
                   | Some (ONorm, s') => drun f rest s'
                   | r => r
                   end
          | DWhile c b =>
              if xev c s =? 0
              then match drun f b s with
                   | Some (ONorm, s') => drun f (DWhile c b :: rest) s'
                   | r => r
                   end
              else drun f rest s
          | DRet => Some (ORet, s)
          | DTrap => Some (OTrap, s)
          | DFree fn => drun f rest (mkDS (dtmp s) (dcur s) (dend s) (callsem fn blk (dmem s)))
          | DCall k a => drun f rest (mkDS (dtmp s) (dcur s) (dend s) (callsem k (xev a s) (dmem s)))
          | DSide g k =>
              if glob g =? 0 then drun f rest s
              else drun f rest (mkDS (dtmp s) (dcur s) (dend s) (sidesem k blk (dmem s)))
          end
      end
  end.

(* ══ THE FAMILY ═════════════════════════════════════════════════════════ *)

Definition release_body (f : Z) (tail : list dstmt) : list dstmt :=
  [ DIf (XLtU XBlk XFloor) [DRet];
    DSetTmp (XSub (XLoad XBlk 0) (XC 1));
    DIf (XEq XTmp (XC (-1))) [DTrap];
    DStore XBlk 0 XTmp;
    DIf (XEqz XTmp) (tail ++ [DFree f]) ].

Theorem release_below_floor : forall f tail n s,
  blk < floor ->
  drun (S (S n)) (release_body f tail) s = Some (ORet, s).
Proof.
  intros f tail n s H. cbn [drun release_body xev].
  destruct (Z.ltb_spec blk floor) as [_ | C]; [ | lia ]. reflexivity.
Qed.

Theorem release_freed_traps : forall f tail n s,
  floor <= blk -> dmem s blk = 0 ->
  drun (S (S (S (S n)))) (release_body f tail) s
  = Some (OTrap, mkDS (-1) (dcur s) (dend s) (dmem s)).
Proof.
  intros f tail n s H R. cbn [drun release_body xev dtmp dcur dend dmem].
  destruct (Z.ltb_spec blk floor) as [C | _]; [ lia | ].
  cbn [Z.eqb]. rewrite Z.add_0_r, R. reflexivity.
Qed.

(* The shared case: one word of memory changes, the count; nothing is called. *)
Theorem release_shared : forall f tail n s,
  floor <= blk -> dmem s blk <> 0 -> dmem s blk <> 1 ->
  drun (S (S (S (S (S (S n)))))) (release_body f tail) s
  = Some (ONorm, mkDS (dmem s blk - 1) (dcur s) (dend s) (upd (dmem s) blk (dmem s blk - 1))).
Proof.
  intros f tail n s H R0 R1. cbn [drun release_body xev dtmp dcur dend dmem].
  destruct (Z.ltb_spec blk floor) as [C | _]; [ lia | ].
  cbn [Z.eqb]. rewrite !Z.add_0_r.
  destruct (Z.eqb_spec (dmem s blk - 1) (-1)) as [E | _]; [ lia | ].
  cbn [Z.eqb].
  destruct (Z.eqb_spec (dmem s blk - 1) 0) as [E | _]; [ lia | ].
  cbn [Z.eqb]. reflexivity.
Qed.

(* It is RuntimeModel's decrement when the count is above 1. *)
Corollary release_shared_realizes_rt_dec : forall f tail n s,
  floor <= blk -> 1 < dmem s blk ->
  exists s', drun (S (S (S (S (S (S n)))))) (release_body f tail) s = Some (ONorm, s')
             /\ rt_dec (dmem s) blk = Some (dmem s').
Proof.
  intros f tail n s H R. eexists. split.
  - apply release_shared; [ exact H | lia | lia ].
  - unfold rt_dec, read_rc, RC_OFFSET. cbn [dmem]. rewrite !Z.add_0_r.
    destruct (Z.leb_spec (dmem s blk) 0) as [C | _]; [ lia | reflexivity ].
Qed.

(* The last reference: the count 0 is written, then the tail and the free run. *)
Theorem release_unique : forall f tail n s,
  floor <= blk -> dmem s blk = 1 ->
  drun (S (S (S (S (S n))))) (release_body f tail) s
  = drun n (tail ++ [DFree f]) (mkDS 0 (dcur s) (dend s) (upd (dmem s) blk 0)).
Proof.
  intros f tail n s H R. cbn [drun release_body xev dtmp dcur dend dmem].
  destruct (Z.ltb_spec blk floor) as [C | _]; [ lia | ].
  cbn [Z.eqb]. rewrite !Z.add_0_r, R. change (1 - 1) with 0. cbn [Z.eqb].
  destruct (drun n (tail ++ [DFree f]) (mkDS 0 (dcur s) (dend s) (upd (dmem s) blk 0))) as [[[ | | ] s'] | ] eqn:E;
    try reflexivity.
  destruct n as [ | n' ]; [ discriminate E | reflexivity ].
Qed.

(* ══ A QUIET TAIL ═══════════════════════════════════════════════════════

   No store, no assignment of the count, no return, no trap, no call with the
   block but the clearing of a side entry: what is left reads memory, moves the
   cursor, and calls. *)

Fixpoint quiet (s : dstmt) : bool :=
  match s with
  | DSetCur _ | DSetEnd _ | DCall _ _ | DSide _ _ => true
  | DIf _ b => (fix all (l : list dstmt) : bool :=
                  match l with [] => true | x :: r => quiet x && all r end) b
  | DWhile _ b => (fix all (l : list dstmt) : bool :=
                     match l with [] => true | x :: r => quiet x && all r end) b
  | DSetTmp _ | DStore _ _ _ | DRet | DTrap | DFree _ => false
  end.

Fixpoint quiet_list (l : list dstmt) : bool :=
  match l with
  | [] => true
  | x :: r => quiet x && quiet_list r
  end.

Lemma quiet_if : forall c b, quiet (DIf c b) = quiet_list b.
Proof. intros c b. cbn [quiet]. induction b as [ | x r IH ]; [ reflexivity | cbn [quiet_list]; rewrite <- IH; reflexivity ]. Qed.

Lemma quiet_while : forall c b, quiet (DWhile c b) = quiet_list b.
Proof. intros c b. cbn [quiet]. induction b as [ | x r IH ]; [ reflexivity | cbn [quiet_list]; rewrite <- IH; reflexivity ]. Qed.

(* A quiet list ends normally if it ends, leaves the count as it was, and keeps
   every property of memory that every call keeps. *)
Lemma quiet_run : forall (P : Mem -> Prop),
  (forall k v m, P m -> P (callsem k v m)) ->
  (forall k v m, P m -> P (sidesem k v m)) ->
  forall n ss s o s',
  quiet_list ss = true ->
  drun n ss s = Some (o, s') ->
  o = ONorm /\ dtmp s' = dtmp s /\ (P (dmem s) -> P (dmem s')).
Proof.
  intros P HP HS n. induction n as [ | n IH ]; intros ss s o s' Q R; [ discriminate R | ].
  destruct ss as [ | st rest ].
  - cbn [drun] in R. inversion R; subst. auto.
  - cbn [quiet_list] in Q. apply andb_prop in Q. destruct Q as [Qs Qr].
    destruct st; try discriminate Qs; cbn [drun] in R.
    + (* DSetCur *) destruct (IH _ _ _ _ Qr R) as [A [B C]]. cbn [dtmp dmem] in *. auto.
    + (* DSetEnd *) destruct (IH _ _ _ _ Qr R) as [A [B C]]. cbn [dtmp dmem] in *. auto.
    + (* DIf *) rewrite quiet_if in Qs.
      destruct (xev c s =? 0).
      * exact (IH _ _ _ _ Qr R).
      * destruct (drun n body s) as [[ob sb] | ] eqn:E; [ | discriminate R ].
        destruct (IH _ _ _ _ Qs E) as [A [B C]]. subst ob.
        destruct (IH _ _ _ _ Qr R) as [A' [B' C']].
        split; [ exact A' | split; [ congruence | auto ] ].
    + (* DWhile *) rewrite quiet_while in Qs.
      destruct (xev c s =? 0).
      * destruct (drun n body s) as [[ob sb] | ] eqn:E; [ | discriminate R ].
        destruct (IH _ _ _ _ Qs E) as [A [B C]]. subst ob.
        assert (Q2 : quiet_list (DWhile c body :: rest) = true).
        { cbn [quiet_list]. rewrite quiet_while, Qs, Qr. reflexivity. }
        destruct (IH _ _ _ _ Q2 R) as [A' [B' C']].
        split; [ exact A' | split; [ congruence | auto ] ].
      * exact (IH _ _ _ _ Qr R).
    + (* DCall *) destruct (IH _ _ _ _ Qr R) as [A [B C]]. cbn [dtmp dmem] in *.
      split; [ exact A | split; [ exact B | intro M; apply C, HP, M ] ].
    + (* DSide *) destruct (glob g =? 0).
      * exact (IH _ _ _ _ Qr R).
      * destruct (IH _ _ _ _ Qr R) as [A [B C]]. cbn [dtmp dmem] in *.
        split; [ exact A | split; [ exact B | intro M; apply C, HS, M ] ].
Qed.

(* A quiet tail and then the free: the run ends normally, and memory is what the
   free made of a memory the tail reached through calls alone. *)
Lemma quiet_then_free : forall (P : Mem -> Prop),
  (forall k v m, P m -> P (callsem k v m)) ->
  (forall k v m, P m -> P (sidesem k v m)) ->
  forall n f tail s o s',
  quiet_list tail = true ->
  drun n (tail ++ [DFree f]) s = Some (o, s') ->
  o = ONorm /\ exists m2, dmem s' = callsem f blk m2 /\ (P (dmem s) -> P m2).
Proof.
  intros P HP HS n. induction n as [ | n IH ]; intros f tail s o s' Q R; [ discriminate R | ].
  destruct tail as [ | st rest ].
  - cbn [app drun] in R. destruct n as [ | n' ]; [ discriminate R | ].
    cbn [drun] in R. inversion R; subst. cbn [dmem]. split; [ reflexivity | ].
    exists (dmem s). auto.
  - cbn [quiet_list] in Q. apply andb_prop in Q. destruct Q as [Qs Qr].
    change ((st :: rest) ++ [DFree f]) with (st :: (rest ++ [DFree f])) in R.
    destruct st; try discriminate Qs; cbn [drun] in R.
    + destruct (IH _ _ _ _ _ Qr R) as [A [m2 [B C]]]. cbn [dmem] in *. eauto.
    + destruct (IH _ _ _ _ _ Qr R) as [A [m2 [B C]]]. cbn [dmem] in *. eauto.
    + rewrite quiet_if in Qs.
      destruct (xev c s =? 0).
      * exact (IH _ _ _ _ _ Qr R).
      * destruct (drun n body s) as [[ob sb] | ] eqn:E; [ | discriminate R ].
        destruct (quiet_run P HP HS _ _ _ _ _ Qs E) as [A [B C]]. subst ob.
        destruct (IH _ _ _ _ _ Qr R) as [A' [m2 [B' C']]].
        split; [ exact A' | exists m2; split; [ exact B' | auto ] ].
    + rewrite quiet_while in Qs.
      destruct (xev c s =? 0).
      * destruct (drun n body s) as [[ob sb] | ] eqn:E; [ | discriminate R ].
        destruct (quiet_run P HP HS _ _ _ _ _ Qs E) as [A [B C]]. subst ob.
        assert (Q2 : quiet_list (DWhile c body :: rest) = true).
        { cbn [quiet_list]. rewrite quiet_while, Qs, Qr. reflexivity. }
        change (DWhile c body :: rest ++ [DFree f]) with ((DWhile c body :: rest) ++ [DFree f]) in R.
        destruct (IH _ _ _ _ _ Q2 R) as [A' [m2 [B' C']]].
        split; [ exact A' | exists m2; split; [ exact B' | auto ] ].
      * exact (IH _ _ _ _ _ Qr R).
    + destruct (IH _ _ _ _ _ Qr R) as [A [m2 [B C]]]. cbn [dmem] in *.
      split; [ exact A | exists m2; split; [ exact B | intro M; apply C, HP, M ] ].
    + destruct (glob g =? 0).
      * exact (IH _ _ _ _ _ Qr R).
      * destruct (IH _ _ _ _ _ Qr R) as [A [m2 [B C]]]. cbn [dmem] in *.
        split; [ exact A | exists m2; split; [ exact B | intro M; apply C, HS, M ] ].
Qed.

(* The unique case of a body with a quiet tail, in one statement: if the run
   ends, it ends normally; memory is `callsem f blk m2` for a memory m2 that
   keeps every property the calls and the clearing of a side entry keep, starting
   from memory with the count 0 written. *)
Theorem release_unique_quiet : forall (P : Mem -> Prop),
  (forall k v m, P m -> P (callsem k v m)) ->
  (forall k v m, P m -> P (sidesem k v m)) ->
  forall f tail n s o s',
  floor <= blk -> dmem s blk = 1 ->
  quiet_list tail = true ->
  drun (S (S (S (S (S n))))) (release_body f tail) s = Some (o, s') ->
  o = ONorm /\ exists m2, dmem s' = callsem f blk m2 /\ (P (upd (dmem s) blk 0) -> P m2).
Proof.
  intros P HP HS f tail n s o s' H R Q E.
  rewrite (release_unique f tail n s H R) in E.
  destruct (quiet_then_free P HP HS _ _ _ _ _ _ Q E) as [A [m2 [B C]]].
  split; [ exact A | exists m2; split; [ exact B | exact C ] ].
Qed.

End Run.

(* ══ THE DECODER ════════════════════════════════════════════════════════

   From the tokens StructuralShipped.tokens makes of a body's bytes (an index
   is one element). It binds the global it reads as the floor, the callee of an
   exit call in front of a trap, and the flag and the callee of a side entry's
   clearing, and reports them; every other opcode,
   local index, memarg and constant is read as it stands, and anything it does
   not know is no tree. *)

Record droles := mkDR {
  d_floor : list Z;        (* globals read as the floor *)
  d_exit : list Z;         (* callees of the exit call in front of a trap *)
  d_side : list (Z * Z)    (* the flag and the callee of a side entry's clearing *)
}.

Inductive dterm : Type := TEnd | TBr0 | TBrIf1.

Fixpoint ddecode_go (fuel : nat) (bs : list Z) (stk : list dexpr) (acc : list dstmt) (ro : droles)
  : option (dterm * list dstmt * list dexpr * list Z * droles) :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | 11 :: r => Some (TEnd, rev acc, stk, r, ro)
      | 12 :: 0 :: 11 :: 11 :: r => Some (TBr0, rev acc, stk, r, ro)
      | 13 :: 1 :: r => Some (TBrIf1, rev acc, stk, r, ro)
      | 15 :: r => (match stk with [] => ddecode_go f r stk (DRet :: acc) ro | _ :: _ => None end)
      | 32 :: i :: r =>
          if i =? 0 then ddecode_go f r (XBlk :: stk) acc ro
          else if i =? 1 then ddecode_go f r (XTmp :: stk) acc ro
          else if i =? 2 then ddecode_go f r (XCur :: stk) acc ro
          else if i =? 3 then ddecode_go f r (XEnd :: stk) acc ro
          else None
      | 33 :: i :: r =>
          match stk with
          | v :: stk' =>
              if i =? 1 then (match stk' with [] => ddecode_go f r stk' (DSetTmp v :: acc) ro | _ :: _ => None end)
              else if i =? 2 then (match stk' with [] => ddecode_go f r stk' (DSetCur v :: acc) ro | _ :: _ => None end)
              else if i =? 3 then (match stk' with [] => ddecode_go f r stk' (DSetEnd v :: acc) ro | _ :: _ => None end)
              else None
          | [] => None
          end
      | 35 :: g :: 4 :: 64 :: 32 :: 0 :: 65 :: 0 :: 16 :: k :: 26 :: 11 :: r =>
          (* global.get g; if; local.get 0; i32.const 0; call k; drop; end *)
          (match stk with [] => ddecode_go f r stk (DSide g k :: acc) (mkDR (d_floor ro) (d_exit ro) ((g, k) :: d_side ro)) | _ :: _ => None end)
      | 35 :: g :: r => ddecode_go f r (XFloor :: stk) acc (mkDR (g :: d_floor ro) (d_exit ro) (d_side ro))
      | 40 :: 2 :: off :: r =>
          if off <? 128 then
            match stk with
            | a :: stk' => ddecode_go f r (XLoad a off :: stk') acc ro
            | [] => None
            end
          else None
      | 54 :: 2 :: off :: r =>
          if off <? 128 then
            match stk with
            | v :: a :: stk' => (match stk' with [] => ddecode_go f r stk' (DStore a off v :: acc) ro | _ :: _ => None end)
            | _ => None
            end
          else None
      | 65 :: 1 :: 16 :: x :: 0 :: r =>
          (* i32.const 1; call x; unreachable: the trap as it ships *)
          (match stk with [] => ddecode_go f r stk (DTrap :: acc) (mkDR (d_floor ro) (x :: d_exit ro) (d_side ro)) | _ :: _ => None end)
      | 65 :: b :: r =>
          if b <? 128 then ddecode_go f r (XC (StructuralDecode.sleb1 b) :: stk) acc ro else None
      | 69 :: r =>
          match stk with
          | a :: stk' => ddecode_go f r (XEqz a :: stk') acc ro
          | [] => None
          end
      | 70 :: r =>
          match stk with
          | b :: a :: stk' => ddecode_go f r (XEq a b :: stk') acc ro
          | _ => None
          end
      | 73 :: r =>
          match stk with
          | b :: a :: stk' => ddecode_go f r (XLtU a b :: stk') acc ro
          | _ => None
          end
      | 79 :: r =>
          match stk with
          | b :: a :: stk' => ddecode_go f r (XGeU a b :: stk') acc ro
          | _ => None
          end
      | 106 :: r =>
          match stk with
          | b :: a :: stk' => ddecode_go f r (XAdd a b :: stk') acc ro
          | _ => None
          end
      | 107 :: r =>
          match stk with
          | b :: a :: stk' => ddecode_go f r (XSub a b :: stk') acc ro
          | _ => None
          end
      | 0 :: r => (match stk with [] => ddecode_go f r stk (DTrap :: acc) ro | _ :: _ => None end)
      | 16 :: x :: r =>
          match stk with
          | XBlk :: stk' => (match stk' with [] => ddecode_go f r stk' (DFree x :: acc) ro | _ :: _ => None end)
          | a :: stk' => (match stk' with [] => ddecode_go f r stk' (DCall x a :: acc) ro | _ :: _ => None end)
          | [] => None
          end
      | 4 :: 64 :: r =>
          match stk with
          | c :: stk' =>
              match ddecode_go f r [] [] ro with
              | Some (TEnd, b, [], rest, ro') => (match stk' with [] => ddecode_go f rest stk' (DIf c b :: acc) ro' | _ :: _ => None end)
              | _ => None
              end
          | [] => None
          end
      | 2 :: 64 :: 3 :: 64 :: r =>
          match ddecode_go f r [] [] ro with
          | Some (TBrIf1, [], [c], r1, ro1) =>
              match ddecode_go f r1 [] [] ro1 with
              | Some (TBr0, b, [], rest, ro2) => (match stk with [] => ddecode_go f rest stk (DWhile c b :: acc) ro2 | _ :: _ => None end)
              | _ => None
              end
          | _ => None
          end
      | _ => None
      end
  end.

(* One full body: an empty stack at the start, drained at its closing `end`,
   nothing after it. *)
Definition ddecode (ts : list Z) : option (list dstmt * droles) :=
  match ddecode_go (S (length ts)) ts [] [] (mkDR [] [] []) with
  | Some (TEnd, ss, [], [], ro) => Some (ss, ro)
  | _ => None
  end.

Definition ddecode_bytes (bs : list Z) : option (list dstmt * droles) :=
  match StructuralShipped.tokens bs with
  | Some ts => ddecode ts
  | None => None
  end.

(* ══ THE VERDICT ════════════════════════════════════════════════════════ *)

Fixpoint split_last (l : list dstmt) : option (list dstmt * dstmt) :=
  match l with
  | [] => None
  | [x] => Some ([], x)
  | x :: r => match split_last r with
              | Some (a, z) => Some (x :: a, z)
              | None => None
              end
  end.

Lemma split_last_app : forall l a z, split_last l = Some (a, z) -> l = a ++ [z].
Proof.
  induction l as [ | x r IH ]; intros a z H; [ discriminate H | ].
  destruct r as [ | y r' ].
  - cbn in H. inversion H; subst. reflexivity.
  - cbn [split_last] in H. cbn [split_last] in IH.
    destruct (match r' with
              | [] => Some ([], y)
              | _ :: _ => match split_last r' with
                          | Some (a0, z0) => Some (y :: a0, z0)
                          | None => None
                          end
              end) as [[a0 z0] | ] eqn:E; [ | discriminate H ].
    inversion H; subst. rewrite (IH a0 z eq_refl). reflexivity.
Qed.

(* What a tail hands on, read off its text: every call's one argument is a word
   LOADED from the block or from the cursor's place, and no call (and no
   clearing of a side entry) goes to the function the body frees through. So a
   body that hands the block itself to the free a second time, under whatever
   arithmetic, is not of the family. *)
Definition handed (a : dexpr) : bool :=
  match a with
  | XLoad XBlk _ | XLoad XCur _ => true
  | _ => false
  end.

Fixpoint hands (fr : Z) (s : dstmt) : bool :=
  match s with
  | DCall k a => handed a && negb (k =? fr)
  | DSide _ k => negb (k =? fr)
  | DIf _ b => (fix all (l : list dstmt) : bool :=
                  match l with [] => true | x :: r => hands fr x && all r end) b
  | DWhile _ b => (fix all (l : list dstmt) : bool :=
                     match l with [] => true | x :: r => hands fr x && all r end) b
  | _ => true
  end.

Definition hands_list (fr : Z) (l : list dstmt) : bool := forallb (hands fr) l.

(* The five statements, and what stands under the last test. *)
Definition release_inner (ss : list dstmt) : option (list dstmt) :=
  match ss with
  | [ DIf (XLtU XBlk XFloor) [DRet];
      DSetTmp (XSub (XLoad XBlk 0) (XC 1));
      DIf (XEq XTmp (XC (-1))) [DTrap];
      DStore XBlk 0 XTmp;
      DIf (XEqz XTmp) inner ] => Some inner
  | _ => None
  end.

Lemma release_inner_form : forall ss inner,
  release_inner ss = Some inner ->
  ss = [ DIf (XLtU XBlk XFloor) [DRet];
         DSetTmp (XSub (XLoad XBlk 0) (XC 1));
         DIf (XEq XTmp (XC (-1))) [DTrap];
         DStore XBlk 0 XTmp;
         DIf (XEqz XTmp) inner ].
Proof.
  intros ss inner H. unfold release_inner in H.
  repeat match type of H with
         | match ?x with _ => _ end = Some _ => destruct x; try discriminate H
         end.
  inversion H; subst. reflexivity.
Qed.

(* A body's bytes: its quiet tail, the global it reads as the floor, and whether
   it frees through `free_ix` and exits, in front of its trap, through `exit_ix`. *)
Definition release_verdict (free_ix exit_ix : Z) (bs : list Z)
  : option (list dstmt * list Z * bool) :=
  match ddecode_bytes bs with
  | Some (ss, ro) =>
      match release_inner ss with
      | Some inner =>
          match split_last inner with
          | Some (tail, DFree f) =>
              Some (tail, d_floor ro,
                    quiet_list tail && hands_list f tail && (f =? free_ix)
                    && StructuralShipped.all_are exit_ix (d_exit ro))
          | _ => None
          end
      | None => None
      end
  | None => None
  end.

Definition release_ok (free_ix exit_ix g : Z) (bs : list Z) : bool :=
  match release_verdict free_ix exit_ix bs with
  | Some (_, [g'], true) => g' =? g
  | _ => false
  end.

(* What an accepted body is: its bytes decode to `release_body free_ix tail` for
   a quiet tail that hands on only words loaded from the block or the cursor's
   place and never calls the free, with one global read (g) and every exit call
   the given one. So
   the theorems of the section above are about it. *)
Theorem release_ok_sound : forall free_ix exit_ix g bs,
  release_ok free_ix exit_ix g bs = true ->
  exists tail ro,
    ddecode_bytes bs = Some (release_body free_ix tail, ro)
    /\ quiet_list tail = true
    /\ hands_list free_ix tail = true
    /\ d_floor ro = [g]
    /\ StructuralShipped.all_are exit_ix (d_exit ro) = true.
Proof.
  intros free_ix exit_ix g bs H. unfold release_ok, release_verdict in H.
  destruct (ddecode_bytes bs) as [[ss ro] | ] eqn:D; [ | discriminate H ].
  destruct (release_inner ss) as [inner | ] eqn:I; [ | discriminate H ].
  destruct (split_last inner) as [[tail z] | ] eqn:L; [ | discriminate H ].
  destruct z; try discriminate H.
  destruct (quiet_list tail && hands_list f tail && (f =? free_ix) && StructuralShipped.all_are exit_ix (d_exit ro)) eqn:B;
    [ | destruct (d_floor ro) as [ | ? [ | ? ? ] ]; discriminate H ].
  destruct (d_floor ro) as [ | g' l ] eqn:G; [ discriminate H | ].
  destruct l as [ | ? ? ]; [ | discriminate H ].
  apply andb_prop in B. destruct B as [B X]. apply andb_prop in B. destruct B as [B F].
  apply andb_prop in B. destruct B as [Q Hd].
  apply Z.eqb_eq in F. apply Z.eqb_eq in H. subst.
  exists tail, ro. split; [ | split; [ exact Q | split; [ exact Hd | split; [ exact G | exact X ] ] ] ].
  rewrite (release_inner_form _ _ I), (split_last_app _ _ _ L). reflexivity.
Qed.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════

   Bodies as they ship (function 9 the free, function 1 the exit, global 3 the
   floor), computed by the kernel. *)

(* a record with one child at +12 *)
Definition one_field : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 40;2;12; 16;18; 32;0; 16;9; 11;
   11].

Example one_field_is_a_release :
  release_verdict 9 1 one_field = Some ([DCall 18 (XLoad XBlk 12)], [3], true).
Proof. reflexivity. Qed.

Example one_field_ok : release_ok 9 1 3 one_field = true.
Proof. reflexivity. Qed.

(* a variant: the child at +20 is handed on when the tag at +12 is 1 *)
Definition one_case : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64;
     32;0; 40;2;12; 65;1; 70; 4;64; 32;0; 40;2;20; 16;18; 11;
     32;0; 16;9; 11;
   11].

Example one_case_is_a_release :
  release_verdict 9 1 one_case
  = Some ([DIf (XEq (XLoad XBlk 12) (XC 1)) [DCall 18 (XLoad XBlk 20)]], [3], true).
Proof. reflexivity. Qed.

(* a list: every word from +12 to +12 + the length word is handed on *)
Definition elements : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64;
     32;0; 65;12; 106; 33;2;
     32;2; 32;0; 40;2;4; 106; 33;3;
     2;64; 3;64; 32;2; 32;3; 79; 13;1;
       32;2; 40;2;0; 16;18;
       32;2; 65;4; 106; 33;2;
     12;0; 11; 11;
     32;0; 16;9; 11;
   11].

Example elements_is_a_release :
  release_verdict 9 1 elements
  = Some ([DSetCur (XAdd XBlk (XC 12));
           DSetEnd (XAdd XCur (XLoad XBlk 4));
           DWhile (XGeU XCur XEnd)
             [DCall 18 (XLoad XCur 0); DSetCur (XAdd XCur (XC 4))]], [3], true).
Proof. reflexivity. Qed.

Definition a_list_head (a : Z) : Z := if a =? 500 then 1 else 0.
Definition log_call0 (k v : Z) (m : Mem) : Mem := upd (upd m (9000 + m 9000 + 1) v) 9000 (m 9000 + 1).

(* a map's spine: its entry in the index side table is cleared under the flag
   (global 5, function 30), then the block is freed *)
Definition map_spine : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 35;5; 4;64; 32;0; 65;0; 16;30; 26; 11; 32;0; 16;9; 11;
   11].

Example map_spine_is_a_release :
  release_verdict 9 1 map_spine = Some ([DSide 5 30], [3], true).
Proof. reflexivity. Qed.

(* with the flag down nothing is cleared; with it up the clearing runs before the free *)
Example the_side_entry_is_cleared_under_the_flag :
  match release_verdict 9 1 map_spine with
  | Some (tail, _, _) =>
      let run g := match drun 500 0 log_call0 (fun _ => g) (fun k b m => upd m 8000 (k + b)) 60
                               (release_body 9 tail) (mkDS 0 0 0 a_list_head) with
                   | Some (ONorm, s) => [dmem s 8000; dmem s 9000; dmem s 9001]
                   | _ => []
                   end in
      (run 0, run 1)
  | None => ([], [])
  end = ([0; 1; 500], [530; 1; 500]).
Proof. reflexivity. Qed.

(* REFUSED: the free through another function than the one named. *)
Example freeing_elsewhere_is_refused : release_ok 8 1 3 one_field = false.
Proof. reflexivity. Qed.

(* REFUSED: a store in the tail (the child's word is overwritten before the free). *)
Definition a_store_in_the_tail : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 65;0; 54;2;12; 32;0; 16;9; 11;
   11].

Example a_store_in_the_tail_is_refused : release_ok 9 1 3 a_store_in_the_tail = false.
Proof. reflexivity. Qed.

(* REFUSED: the count test dropped (the children are handed on while the block is shared). *)
Definition no_count_test : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;0; 40;2;12; 16;18; 32;0; 16;9;
   11].

Example no_count_test_is_refused : release_ok 9 1 3 no_count_test = false.
Proof. reflexivity. Qed.

(* REFUSED: the block handed to the free a second time as `block + 0`: the
   decoder reads that call as a call with another value, and `hands` refuses a
   tail that calls the function the body frees through, or hands on anything
   but a loaded word. *)
Definition freed_twice_under_an_addition : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 65;0; 106; 16;9; 32;0; 16;9; 11;
   11].

Example freed_twice_under_an_addition_decodes :
  match release_verdict 9 1 freed_twice_under_an_addition with
  | Some (tail, _, ok) => (tail, ok)
  | None => ([], true)
  end = ([DCall 9 (XAdd XBlk (XC 0))], false).
Proof. reflexivity. Qed.

Example freed_twice_under_an_addition_is_refused : release_ok 9 1 3 freed_twice_under_an_addition = false.
Proof. reflexivity. Qed.

(* REFUSED: the block itself handed to a child's routine under an addition. *)
Definition the_block_handed_on : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 65;0; 106; 16;18; 32;0; 16;9; 11;
   11].

Example the_block_handed_on_is_refused : release_ok 9 1 3 the_block_handed_on = false.
Proof. reflexivity. Qed.

(* REFUSED: the block is freed twice. *)
Definition freed_twice : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 16;9; 32;0; 16;9; 11;
   11].

Example freed_twice_is_refused : release_ok 9 1 3 freed_twice = false.
Proof. reflexivity. Qed.

(* The run of the list body on the last reference, with calls that record what
   they were handed (the argument is written at an address past everything the
   body reads): two elements, then the free. *)
Definition log_call (k v : Z) (m : Mem) : Mem := upd (upd m (9000 + m 9000 + 1) v) 9000 (m 9000 + 1).

Definition a_list (a : Z) : Z :=
  if a =? 500 then 1          (* the count *)
  else if a =? 504 then 8     (* the length word: eight bytes of elements *)
  else if a =? 512 then 700
  else if a =? 516 then 800
  else 0.

Example the_elements_are_handed_on_in_order :
  match release_verdict 9 1 elements with
  | Some (tail, _, _) =>
      match drun 500 0 log_call (fun _ => 0) (fun _ _ m => m) 60 (release_body 9 tail) (mkDS 0 0 0 a_list) with
      | Some (ONorm, s) => [dmem s 500; dmem s 9000; dmem s 9001; dmem s 9002; dmem s 9003]
      | _ => []
      end
  | None => []
  end = [0; 3; 700; 800; 500].
Proof. reflexivity. Qed.

Print Assumptions release_ok_sound.
Print Assumptions release_unique_quiet.
Print Assumptions release_shared_realizes_rt_dec.

(* REFUSED: two fields loaded and left on the stack, then handed on by two
   calls. The second call's word was read BEFORE the first call ran; read as
   two statements it would be read after it (the reader keeps expressions on
   its stack and reads them when a statement is made: a statement is made only
   when nothing is left below its operands -- StructuralShipped.v, at its end). *)
Definition two_fields_pushed_early : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 40;2;12; 32;0; 40;2;16; 16;18; 16;18; 32;0; 16;9; 11;
   11].

Example fields_pushed_before_an_earlier_call_are_no_release :
  release_verdict 9 1 two_fields_pushed_early = None.
Proof. reflexivity. Qed.

(* the same two fields, each loaded right before its call, are one *)
Definition two_fields : list Z :=
  [32;0; 35;3; 73; 4;64; 15; 11;
   32;0; 40;2;0; 65;1; 107; 33;1;
   32;1; 65;127; 70; 4;64; 65;1; 16;1; 0; 11;
   32;0; 32;1; 54;2;0;
   32;1; 69; 4;64; 32;0; 40;2;16; 16;18; 32;0; 40;2;12; 16;18; 32;0; 16;9; 11;
   11].

Example two_fields_are_a_release :
  release_verdict 9 1 two_fields
  = Some ([DCall 18 (XLoad XBlk 16); DCall 18 (XLoad XBlk 12)], [3], true).
Proof. reflexivity. Qed.
