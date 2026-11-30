(* Almide trust spine — a shipped release and the event that records it, read
   from the SHIPPED BYTES and judged in the kernel.

   GuardAcquire.v goes from the record to the bytes: every share the record
   says was taken has its own call of the rc_inc routine. This file goes the
   other way for releases: every call of a release routine the function
   body holds is one the record logged. The proven ownership checker judges
   the record. A release the record does not hold is one that checker never
   judged, and it is how a block is freed while something still points at
   it; so this is the direction that matters for a release.

   For a frame: the release routines' indices, the frame's events that may
   be a release, in the record's order (each names a local or names none),
   and one CERTIFICATE per live release call of the body, in the order the
   calls stand. `release_ok` holds when

     - the certificates are as many as the calls the kernel finds itself
       (`rel_calls` walks the whole body; a call after an unconditional
       branch, a `return` or `unreachable` in its block is not live);
     - a certificate that gives the call an event which names nothing is
       taken as it is; one that gives it an event naming a local comes with
       a holder that local's name stands for and a window, a path
       (GuardPath.v's `pdecs`: it leaves no block it did not open, so it
       lies on every way to the call) that ends in this call, and run over
       expressions the path leaves the holder's expression as the call's
       operand (`rnode_ok`). A holder is what a local holds, or ONE named
       word of the block a local holds as the memory is at the call, or a
       global as it is at the call (`rheld`); a plain name stands for its
       local or a payload word of that local's block, never a header word
       (`names`). The window may pass a call of another function, given
       what that function takes and leaves (`sigs`): the call assigns no
       local of this function, so a value put aside in a local before it
       is still there at the release;
     - no two calls take the same event, unless no run goes through both
       (`apart`): they stand in the two arms of one `if`, or the earlier one
       is followed in its block by `return`, `unreachable` or a tail call
       with no branch and no block between, and no loop holds both.

   `release_sound`: the calls are the ones `rel_calls` computes, each has
   its certificate, and in EVERY run of a named call's window that reaches
   the call, the operand it is handed is the holder's value.

   What this does NOT say, and so is not claimed: that every recorded
   release has a call (an event may be left over: a rebind's release of a
   local that held nothing has no instruction, and a variable's release may
   be a consumption by a callee); that a move's or a hold's event is taken
   only inside the window the record gives it (the name alone is checked);
   that a slot's consume is a release of the value loaded from that slot;
   nor anything about the order of a release and the last use of what it
   releases. Two calls that share an event are in two arms of one `if`, or
   the earlier one is on a way out of the function (`exits`) and no loop
   holds both; two calls no run goes through both of for another reason (a
   branch out of a block, a condition that excludes the other) do not share
   one here, so a frame the byte-level check accepts may be refused. Which
   of the record's events a way out's release is, is not read from where the
   record puts the event: as for the arms, the name alone is checked.

   Computed without a theorem of their own: `rel_calls` (which calls are
   live) and `apart`.

   Not here, and so trusted: that `body` is the bytes of the frame's
   function, that `rels` are the release routines' indices (the anchor
   file's `rcfns`), that `evs` are the frame's events of a kind that may be
   a release (`d`, `o`, `m`, `h`, `r` of the anchor file's `rc` line, which
   the script reads), and GuardPath.v's own list for a path. `sigs` is not
   trusted as given: GuardSigs.v's `sigs_ok` has the kernel read the same
   signatures from the module's type, import and function sections, in a
   statement of its own per module; that a frame's table is part of the one
   so checked is the script's join of the two answers. *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire.
Import ListNotations.
Open Scope Z_scope.

(* ── every live call of a release routine ── *)

Definition rin (x : Z) (xs : list Z) : bool := existsb (Z.eqb x) xs.

(* After it, the rest of its block does not run: `unreachable`, `br`,
   `br_table`, `return`, and the two tail calls. *)
Definition stops (op : Z) : bool :=
  (op =? 0) || (op =? 12) || (op =? 14) || (op =? 15) || (op =? 18) || (op =? 19).

(* `dead`: per block open here, innermost first: whether the block was dead
   where it opened, and whether this point of it is. The function body's own
   level has no entry: it is live until something stops it (`top`). *)
Fixpoint rel_calls (fuel : nat) (rels : list Z) (bs : list Z) (pos : nat)
                   (top : bool) (dead : list (bool * bool))
  : option (list (nat * nat * Z)) :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | [] => Some []
      | op :: r =>
          match step1t bs with
          | None => None
          | Some (w, r') =>
              let used := (length bs - length r')%nat in
              let now := match dead with (_, d) :: _ => d | [] => top end in
              match w with
              | WOpen => rel_calls f rels r' (pos + used) top ((now, now) :: dead)
              | WElse =>
                  match dead with
                  | (was, _) :: rest => rel_calls f rels r' (pos + used) top ((was, was) :: rest)
                  | [] => None
                  end
              | WEnd =>
                  match dead with
                  | _ :: rest => rel_calls f rels r' (pos + used) top rest
                  | [] => rel_calls f rels r' (pos + used) top []
                  end
              | _ =>
                  let after_top := match dead with [] => top || stops op | _ :: _ => top end in
                  let after :=
                    match dead with
                    | (was, d) :: rest => (was, d || stops op) :: rest
                    | [] => []
                    end in
                  let here :=
                    if (op =? 16) || (op =? 18) then
                      match uleb 5 r with
                      | Some (x, _) => if rin x rels && negb now then [(pos, used, x)] else []
                      | None => []
                      end
                    else [] in
                  match rel_calls f rels r' (pos + used) after_top after with
                  | Some cs => Some (here ++ cs)
                  | None => None
                  end
              end
          end
      end
  end.

(* ── a window on every way to its call ──

   GuardAcquire.v's `node_ok` reads its window with `pdeco`, which lets a
   window leave the block it starts in (one way to the call; an acquire asks
   only that an instruction exists). Here the window says what the call is
   handed, so it must lie on every way to the call: `pdec`. *)
(* What a release call is handed, as a certificate says it. A release frees:
   the certificate names the very word, and the memory and the globals are
   the ones the call finds (a word read before a write or a call on the way
   is not the word the block holds at the release). *)
Inductive rholder : Type :=
  | RLocal (l : Z)        (* what local `l` holds *)
  | RWord (l off : Z)     (* the 32-bit word at `off` of the block local `l` holds, in the memory at the call *)
  | RGlobal (g : Z).      (* what global `g` holds at the call *)

Definition rheld (h : rholder) (e : list (Z * ptm)) (m g : nat) (t : ptm) : bool :=
  match h with
  | RLocal l => ptm_eqb t (plook e l)
  | RWord l off =>
      match t with
      | XM v op off' a => (op =? 40) && (off' =? off) && Nat.eqb v m && ptm_eqb a (plook e l)
      | _ => false
      end
  | RGlobal x =>
      match t with
      | XG v x' => (x' =? x) && Nat.eqb v g
      | _ => false
      end
  end.

(* The same in the machine's own terms: `mv` and `gv` number the memory and
   the globals the call finds. *)
Definition rhanded (mem : nat -> Z -> Z -> Z) (G : nat -> Z -> Z) (mv gv : nat)
                   (h : rholder) (loc : Z -> Z) (a : Z) : Prop :=
  match h with
  | RLocal l => a = loc l
  | RWord l off => a = mem mv 40 (u32 (loc l) + off)
  | RGlobal x => a = G gv x
  end.

Definition rnode_ok (sigs : list (Z * (nat * bool))) (alloc r : Z) (bs : list Z) (h : rholder) : bool :=
  match pdecs sigs alloc (S (length bs + 0)) bs [] [] with
  | Some (ws, FCall f) =>
      (f =? r)
      && match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => rheld h (penv s) (pmem s) (pglo s) t
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

Theorem rnode_sound : forall sigs alloc r bs h,
  rnode_ok sigs alloc r bs h = true ->
  exists ws,
    pdecs sigs alloc (S (length bs + 0)) bs [] [] = Some (ws, FCall r)
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists a rr, stk = a :: rr /\ rhanded mem G mv gv h loc a.
Proof.
  intros sigs alloc r bs h H. unfold rnode_ok in H.
  destruct (pdecs sigs alloc (S (length bs + 0)) bs [] []) as [[ws f]|] eqn:Ed; [| discriminate H].
  destruct f as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. apply Z.eqb_eq in Hf. subst f.
  exists ws. split; [reflexivity |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & Hl & _ & _ & Hm & Hg & _).
  destruct (pstk s) as [|t rr] eqn:Et; [discriminate H |].
  exists (pden L0 G mem ret hav jv uo bo t), (map (pden L0 G mem ret hav jv uo bo) rr ++ under).
  split; [subst stk; reflexivity |].
  destruct h as [l | l off | g]; cbn [rheld rhanded] in *.
  - apply ptm_eqb_eq in H. subst t. symmetry. apply Hl.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [H Ha].
    apply andb_prop in H. destruct H as [H Hv].
    apply andb_prop in H. destruct H as [Ho Hoff].
    apply Z.eqb_eq in Ho. apply Z.eqb_eq in Hoff. apply Nat.eqb_eq in Hv.
    apply ptm_eqb_eq in Ha. subst op1 off1 v1 a1.
    cbn [pden]. rewrite <- Hl. rewrite Hm. reflexivity.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [Hx Hv].
    apply Z.eqb_eq in Hx. apply Nat.eqb_eq in Hv. subst g1 v1.
    cbn [pden]. rewrite Hg. reflexivity.
Qed.

(* ── a credit that was moved ──

   The record's `m` and `h` events say a local's credit MOVES over a stretch
   of the body: the value is put aside (`local.get n ; local.set t ;
   i32.const 0 ; local.set n`), the stretch goes on with the copy, and one
   way through it releases the copy (the other reuses the block in place).
   At that release the local no longer holds what is released, and no
   holder above names it.

   `rmoved_ok`: the window runs from the stretch's first byte to the call,
   and what the call is handed is what local `l` held WHERE THE WINDOW
   STARTS. The window's first byte is not the certificate's to choose: it is
   the first byte of the stretch the record gives for the event
   (`rel_ok1`). *)
Definition rmoved_ok (sigs : list (Z * (nat * bool))) (alloc r : Z) (bs : list Z) (l : Z) : bool :=
  match pdecs sigs alloc (S (length bs + 0)) bs [] [] with
  | Some (ws, FCall f) =>
      (f =? r)
      && match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => ptm_eqb t (XL l)
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

Theorem rmoved_sound : forall sigs alloc r bs l,
  rmoved_ok sigs alloc r bs l = true ->
  exists ws,
    pdecs sigs alloc (S (length bs + 0)) bs [] [] = Some (ws, FCall r)
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists rr, stk = L0 l :: rr.
Proof.
  intros sigs alloc r bs l H. unfold rmoved_ok in H.
  destruct (pdecs sigs alloc (S (length bs + 0)) bs [] []) as [[ws f]|] eqn:Ed; [| discriminate H].
  destruct f as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. apply Z.eqb_eq in Hf. subst f.
  exists ws. split; [reflexivity |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _).
  destruct (pstk s) as [|t rr] eqn:Et; [discriminate H |].
  apply ptm_eqb_eq in H. subst t.
  exists (map (pden L0 G mem ret hav jv uo bo) rr ++ under).
  subst stk. reflexivity.
Qed.

(* ── one call's certificate ── *)

Inductive rcert : Type :=
  | RNamed (e : nat) (h : rholder) (a : nat)
       (* event number `e` names a local; `h` is a holder that name stands
          for; the window starts at byte `a` and ends in the call *)
  | RFree (e : nat)
       (* event number `e` names nothing *)
  | RMoved (e : nat).
       (* event number `e` is a move of the local it names over a stretch of
          the body the call stands in; the call is handed what that local
          held at the stretch's first byte *)

Definition ev_of (c : rcert) : nat :=
  match c with RNamed e _ _ => e | RFree e => e | RMoved e => e end.

(* What a recorded name stands for. A plain name is a local: what the local
   holds, or a word of the PAYLOAD of the block it holds (offset 12 or more:
   an element, a field; never one of the block's own three header words).
   The recorder's pseudo locals: 0xA000_0000 | local is the occupant of the
   C-319 cell that local holds, its first payload word; 0xC000_0000 | global
   is a global. *)
Definition names (h : rholder) (n : Z) : bool :=
  match h with
  | RLocal l => (l =? n) && (n <? 2684354560)
  | RWord l off =>
      ((l =? n) && (n <? 2684354560) && (12 <=? off))
      || ((n =? 2684354560 + l) && (0 <=? l) && (l <? 536870912) && (off =? 12))
  | RGlobal g => (n =? 3221225472 + g) && (0 <=? g) && (g <? 1073741824)
  end.

(* Event `e` is a move of a local over bytes `a` to `b` of the body (`mvs`:
   per event, the stretch the record gives for it when it is a move), the
   call stands in the stretch, and the window from `a` to the call hands it
   what that local held at `a`. *)
Definition moved_ok1 (mvs : list (option (nat * nat))) (sigs : list (Z * (nat * bool))) (alloc : Z)
                     (body : list Z) (evs : list (option Z)) (call : nat * nat * Z) (e : nat) : bool :=
  let '(p, used, r) := call in
  match nth_error evs e, nth_error mvs e with
  | Some (Some n), Some (Some (a, b)) =>
      (0 <=? n) && (n <? 2684354560)
      && (a <=? p)%nat && (p <=? b)%nat
      && starts (S (length body)) body a
      && rmoved_ok sigs alloc r (sub body a (p + used - a)) n
  | _, _ => false
  end.

Definition rel_ok1 (mvs : list (option (nat * nat))) (sigs : list (Z * (nat * bool))) (alloc : Z)
                   (body : list Z) (evs : list (option Z))
                   (call : nat * nat * Z) (c : rcert) : bool :=
  let '(p, used, r) := call in
  match c with
  | RFree e =>
      match nth_error evs e with
      | Some None => true
      | _ => false
      end
  | RNamed e h a =>
      match nth_error evs e with
      | Some (Some n) =>
          names h n
          && (a <=? p)%nat
          && starts (S (length body)) body a
          && rnode_ok sigs alloc r (sub body a (p + used - a)) h
      | _ => false
      end
  | RMoved e => moved_ok1 mvs sigs alloc body evs (p, used, r) e
  end.

(* ── two calls, one event: the two arms of an `if` ──

   `p < q` are bytes where instructions start. Walking out from `p`: the
   first `else` or `end` it meets that it did not open closes or splits the
   construct `p` stands in. At an `else` (byte `e`), `p` is in the first arm
   of an `if` whose `end` is at `z`: `q` between them is in the second arm,
   and no run goes through both; `q` before `e` follows `p` in the same arm.
   At an `end` (byte `z`), `q` before it follows `p` in the same block.
   Either way a `q` beyond `z` is looked for from the construct around. *)
Fixpoint arms (fuel : nat) (body : list Z) (p q : nat) : bool :=
  match fuel with
  | O => false
  | S f =>
      match leaves (S (length body)) 0 (skipn p body) p with
      | Some (true, e) =>
          if (q <=? e)%nat then false
          else
            match leaves (S (length body)) 0 (skipn (S e) body) (S e) with
            | Some (false, z) => if (q <? z)%nat then true else arms f body (S z) q
            | _ => false
            end
      | Some (false, z) => if (q <=? z)%nat then false else arms f body (S z) q
      | None => false
      end
  end.

(* ── two calls, one event: a call on the way out ──

   A function that leaves early releases on that way out what it would have
   released at its end: `local.get x ; call $release ; return` inside an
   arm, and the same release again after the arms meet. The record holds the
   release once. The two calls are not in two arms of one `if`, and no run
   goes through both: after the first, the function is left.

   `exit_at`: from the instruction at the head of `bs` (byte `pos`) on, the
   instructions that follow in its block -- none opens or closes a block,
   none branches -- come to `return`, `unreachable` or a tail call, at the
   byte the answer gives. A run that reaches the head runs every instruction
   up to that one, and nothing of this function after it: a call BEFORE that
   byte is on the same way (two releases there are two releases of one run),
   a call AFTER it is not. *)
Fixpoint exit_at (fuel : nat) (bs : list Z) (pos : nat) : option nat :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | [] => None
      | op :: _ =>
          if (op =? 0) || (op =? 15) || (op =? 18) || (op =? 19) then Some pos
          else if (op =? 12) || (op =? 13) || (op =? 14) then None
          else
            match step1t bs with
            | Some (WOpen, _) => None
            | Some (WElse, _) => None
            | Some (WEnd, _) => None
            | Some (_, r) => exit_at f r (pos + (length bs - length r))
            | None => None
            end
      end
  end.

(* Some `loop` open at byte `p` is still open at byte `q` (`p < q`): a run
   that passed `q` may come round to `p`. `open`: per block open here,
   innermost first, whether it is a `loop` that opened before `p`. Where the
   walk cannot tell, the answer is the cautious one. *)
Fixpoint loop_holds (fuel : nat) (bs : list Z) (pos p q : nat) (open : list bool) : bool :=
  match fuel with
  | O => true
  | S f =>
      if (q <=? pos)%nat then existsb (fun b => b) open
      else
        match bs with
        | [] => true
        | op :: _ =>
            match step1t bs with
            | None => true
            | Some (w, r) =>
                let used := (length bs - length r)%nat in
                match w with
                | WOpen => loop_holds f r (pos + used) p q (((op =? 3) && (pos <? p)%nat) :: open)
                | WEnd => loop_holds f r (pos + used) p q (tl open)
                | _ => loop_holds f r (pos + used) p q open
                end
            end
        end
  end.

(* `p < q`: the two arms of one `if`; or `p` on a way out that is left BEFORE
   `q` (the instruction that leaves stands at a byte below `q`), and no loop
   holds both (then `q` did not run before `p` either). *)
Definition apart (fuel : nat) (body : list Z) (p q : nat) : bool :=
  (* `if`, not `||` and `&&`: a walk is made only when the one before it did
     not settle the answer *)
  if arms fuel body p q then true
  else
    match exit_at fuel (skipn p body) p with
    | Some x => if (x <? q)%nat then negb (loop_holds fuel body 0 p q []) else false
    | None => false
    end.

Fixpoint distinct_from (body : list Z) (p e : nat)
                       (rest : list ((nat * nat * Z) * rcert)) : bool :=
  match rest with
  | [] => true
  | ((q, _, _), c) :: r =>
      (* `if`, not `||`: the walk is made only for two calls of one event *)
      (if Nat.eqb (ev_of c) e then apart (S (length body)) body p q else true)
      && distinct_from body p e r
  end.

Fixpoint distinct (body : list Z) (xs : list ((nat * nat * Z) * rcert)) : bool :=
  match xs with
  | [] => true
  | ((p, _, _), c) :: r => distinct_from body p (ev_of c) r && distinct body r
  end.

(* ── the frame ── *)

Definition release_ok (mvs : list (option (nat * nat))) (sigs : list (Z * (nat * bool))) (alloc : Z)
                      (rels : list Z) (body : list Z)
                      (evs : list (option Z)) (cs : list rcert) : bool :=
  match rel_calls (S (length body)) rels body O false [] with
  | Some calls =>
      Nat.eqb (length calls) (length cs)
      && forallb (fun x => rel_ok1 mvs sigs alloc body evs (fst x) (snd x)) (combine calls cs)
      && distinct body (combine calls cs)
  | None => false
  end.

(* What a certificate says of its call, in the machine's own terms. *)
Definition says (mvs : list (option (nat * nat))) (sigs : list (Z * (nat * bool))) (alloc : Z)
                (body : list Z) (evs : list (option Z))
                (call : nat * nat * Z) (c : rcert) : Prop :=
  let '(p, used, r) := call in
  match c with
  | RFree e => nth_error evs e = Some None
  | RNamed e h a =>
      exists n,
        nth_error evs e = Some (Some n)
        /\ names h n = true
        /\ exists ws,
             pdecs sigs alloc (S (length (sub body a (p + used - a)) + 0)) (sub body a (p + used - a)) [] []
             = Some (ws, FCall r)
             /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
                  qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
                  exists x rr, stk = x :: rr /\ rhanded mem G mv gv h loc x
  | RMoved e =>
      (* the event names a local and is a move over bytes `a` to `b`; the
         call stands there; every run of the instructions from `a` to the
         call leaves on top what that local held when it started *)
      exists n a b,
        nth_error evs e = Some (Some n)
        /\ nth_error mvs e = Some (Some (a, b))
        /\ 0 <= n < 2684354560
        /\ (a <= p <= b)%nat
        /\ exists ws,
             pdecs sigs alloc (S (length (sub body a (p + used - a)) + 0)) (sub body a (p + used - a)) [] []
             = Some (ws, FCall r)
             /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
                  qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
                  exists rr, stk = L0 n :: rr
  end.

Lemma rel_ok1_sound : forall mvs sigs alloc body evs call c,
  rel_ok1 mvs sigs alloc body evs call c = true -> says mvs sigs alloc body evs call c.
Proof.
  intros mvs sigs alloc body evs [[p used] r] c H. unfold rel_ok1 in H. unfold says.
  destruct c as [e h a | e | e].
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    apply andb_prop in H. destruct H as [H Hn].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [Hnm _].
    exists n. split; [reflexivity |]. split; [exact Hnm |].
    exact (rnode_sound sigs alloc r (sub body a (p + used - a)) h Hn).
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H. reflexivity.
  - unfold moved_ok1 in H.
    destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    destruct (nth_error mvs e) as [[[a b]|]|] eqn:Em; try discriminate H.
    apply andb_prop in H. destruct H as [H Hm].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H Hb].
    apply andb_prop in H. destruct H as [H Ha].
    apply andb_prop in H. destruct H as [Hn0 Hn1].
    apply Z.leb_le in Hn0. apply Z.ltb_lt in Hn1.
    apply Nat.leb_le in Ha. apply Nat.leb_le in Hb.
    exists n, a, b. split; [reflexivity |]. split; [reflexivity |].
    split; [split; assumption |]. split; [split; assumption |].
    exact (rmoved_sound sigs alloc r (sub body a (p + used - a)) n Hm).
Qed.

Theorem release_sound : forall mvs sigs alloc rels body evs cs,
  release_ok mvs sigs alloc rels body evs cs = true ->
  exists calls,
    rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall call c, In (call, c) (combine calls cs) -> says mvs sigs alloc body evs call c)
    /\ distinct body (combine calls cs) = true.
Proof.
  intros mvs sigs alloc rels body evs cs H. unfold release_ok in H.
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|] eqn:Ec; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hd].
  apply andb_prop in H. destruct H as [Hl Hf].
  exists calls. split; [reflexivity |].
  split; [apply Nat.eqb_eq; exact Hl |].
  split; [| exact Hd].
  intros call c Hin.
  rewrite forallb_forall in Hf.
  exact (rel_ok1_sound mvs sigs alloc body evs call c (Hf (call, c) Hin)).
Qed.

Print Assumptions release_sound.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `local.get 0 ; call 7 ; end`, function 7 a release routine, the record
   holding one release of local 0. *)
Example a_recorded_release_is_accepted :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 11 ] [ Some 0 ] [ RNamed O (RLocal 0) O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The record holds a release of local 1; the call releases local 0. *)
Example a_release_of_another_local_is_refused :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 11 ] [ Some 1 ] [ RNamed O (RLocal 0) O ] = false.
Proof. vm_compute. reflexivity. Qed.

Example nor_may_the_certificate_name_the_recorded_local_and_point_at_another :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 11 ] [ Some 1 ] [ RNamed O (RLocal 1) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A release the record does not hold at all: no certificate can be given,
   and none is no answer. *)
Example a_release_with_no_event_is_refused :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 11 ] [] [] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; call 7 ; local.get 0 ; call 7 ; end`: one recorded release,
   two calls. The second has no event of its own. *)
Example a_doubled_release_is_refused :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 32; 0; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) O; RNamed O (RLocal 0) 4%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* With two recorded releases it is two events. *)
Example two_recorded_releases_are_two_calls :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 32; 0; 16; 7; 11 ] [ Some 0; Some 0 ]
    [ RNamed O (RLocal 0) O; RNamed 1%nat (RLocal 0) 4%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 1 ; if ; local.get 0 ; call 7 ; else ; local.get 0 ; call 7 ;
   end ; end`: one recorded release, a call in each arm. A run goes through
   one of them. *)
Example the_two_arms_of_an_if_share_one_event :
  release_ok [] [] 99 [7] [ 32; 1; 4; 64; 32; 0; 16; 7; 5; 32; 0; 16; 7; 11; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) 4%nat; RNamed O (RLocal 0) 9%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 1 ; if ; local.get 0 ; call 7 ; end ; local.get 0 ; call 7 ;
   end`: the second call follows the `if`; a run may make both. *)
Example a_call_after_the_if_does_not_share_with_one_inside :
  release_ok [] [] 99 [7] [ 32; 1; 4; 64; 32; 0; 16; 7; 11; 32; 0; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) 4%nat; RNamed O (RLocal 0) 9%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; call 7 ; return ; local.get 0 ; call 7 ; end`: the second
   call is after a `return` in its block. It is not live and needs no event. *)
Example a_call_after_a_return_is_not_live :
  release_ok [] [] 99 [7] [ 32; 0; 16; 7; 15; 32; 0; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 1 ; if ; return ; end ; local.get 0 ; call 7 ; end`: a `return`
   inside an `if` leaves the code after the `if` live. *)
Example a_return_inside_an_if_stops_only_that_arm :
  release_ok [] [] 99 [7] [ 32; 1; 4; 64; 15; 11; 32; 0; 16; 7; 11 ] [] [] = false.
Proof. vm_compute. reflexivity. Qed.

(* An event that names nothing takes any release call. *)
Example an_unnamed_event_takes_any_call :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 12; 16; 7; 11 ] [ None ] [ RFree O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* A call of a function that is no release routine is not asked about. *)
Example a_call_of_another_function_needs_no_event :
  release_ok [] [] 99 [7] [ 32; 0; 16; 8; 26; 11 ] [] [] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; local.set 5 ; local.get 1 ; call 8 ; drop ; local.get 5 ;
   call 7 ; end`: local 0's value is put aside in local 5, function 8 is
   called (one operand, one value left), and the release is handed local 5.
   The record names local 0. The call of function 8 assigns no local of this
   function, so local 5 still holds what local 0 holds: with function 8's
   signature the window starts at the copy and shows it. *)
Example a_copy_made_before_a_call_is_still_the_holders_value :
  release_ok [] [(8,(1%nat, true))] 99 [7] [ 32; 0; 33; 5; 32; 1; 16; 8; 26; 32; 5; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Without the signature no window passes the call, and one that starts
   after it shows only "local 5". *)
Example and_a_window_that_starts_after_the_call_does_not_show_it :
  release_ok [] [] 99 [7] [ 32; 0; 33; 5; 32; 1; 16; 8; 26; 32; 5; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) 9%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load offset=12 ; local.set 5 ; local.get 1 ; call 8 ;
   drop ; local.get 5 ; call 7 ; end`: the occupant of the cell local 0 holds
   was read BEFORE function 8 is called and is released after it. The call
   may have written the cell: what was read is not known to be the occupant
   at the release, and the certificate is refused. *)
Example a_word_read_before_a_call_is_not_the_word_at_the_release :
  release_ok [] [(8,(1%nat, true))] 99 [7]
    [ 32; 0; 40; 2; 12; 33; 5; 32; 1; 16; 8; 26; 32; 5; 16; 7; 11 ] [ Some 2684354560 ]
    [ RNamed O (RWord 0 12) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A signature that takes one operand too many empties the stack: no path. *)
Example a_signature_the_stack_cannot_pay_is_no_path :
  release_ok [] [(8,(2%nat, true))] 99 [7] [ 32; 0; 33; 5; 32; 1; 16; 8; 26; 32; 5; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load offset=12 ; call 7 ; end`: the occupant of the
   cell local 0 holds, recorded under the cell's pseudo local. *)
Example a_cell_occupant_is_released_under_the_cells_name :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 12; 16; 7; 11 ] [ Some 2684354560 ]
    [ RNamed O (RWord 0 12) O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The same call under a plain name: a word of the payload of the block
   local 0 holds (an element, a field). *)
Example a_payload_word_is_released_under_the_locals_name :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 16; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RWord 0 16) O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load offset=4 ; call 7 ; end`: the block's LENGTH word
   handed to the release routine. The record's "release of local 0" does not
   stand for a header word of the block local 0 holds. *)
Example a_header_word_is_no_release_of_the_local :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 4; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RWord 0 4) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Nor may the certificate name one word and the call be handed another. *)
Example nor_is_the_word_at_another_offset_the_word_named :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 4; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RWord 0 12) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A cell's occupant is its first payload word and no other. *)
Example a_cells_occupant_is_at_offset_twelve :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 16; 16; 7; 11 ] [ Some 2684354560 ]
    [ RNamed O (RWord 0 16) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load offset=12 ; local.get 0 ; local.get 1 ; i32.store
   offset=12 ; call 7 ; end`: the occupant is read, the cell is overwritten,
   and what was read is released. It is the OLD occupant: not the word the
   cell holds at the call. *)
Example a_word_read_before_a_store_is_not_the_word_at_the_release :
  release_ok [] [] 99 [7] [ 32; 0; 40; 2; 12; 32; 0; 32; 1; 54; 2; 12; 16; 7; 11 ] [ Some 2684354560 ]
    [ RNamed O (RWord 0 12) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* ── a moved credit ──

   `local.get 0 ; local.set 1 ; i32.const 0 ; local.set 0 ; local.get 1 ;
   call 7 ; end`: local 0's value is put aside in local 1, local 0 is
   cleared, and the copy is released (the call is at byte 10). The record's
   event names local 0. *)

(* As a plain release of local 0 it is refused: at the call local 0 holds 0. *)
Example a_moved_credit_is_no_release_of_what_the_local_holds_now :
  release_ok [ None ] [] 99 [7] [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 7; 11 ] [ Some 0 ]
    [ RNamed O (RLocal 0) O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* With the record saying the credit moves over bytes 0 to 10, it is the
   release of what local 0 held at byte 0. *)
Example a_moved_credit_is_released_under_its_locals_name :
  release_ok [ Some (0%nat, 10%nat) ] [] 99 [7] [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 7; 11 ] [ Some 0 ]
    [ RMoved O ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Not when the record gives the event no stretch (it is not a move) ... *)
Example an_event_that_is_no_move_takes_no_moved_credit :
  release_ok [ None ] [] 99 [7] [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 7; 11 ] [ Some 0 ]
    [ RMoved O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* ... nor when the call stands outside the stretch ... *)
Example nor_a_call_outside_the_stretch :
  release_ok [ Some (0%nat, 6%nat) ] [] 99 [7] [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 7; 11 ] [ Some 0 ]
    [ RMoved O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* ... nor when the event names another local than the one put aside ... *)
Example nor_another_locals_credit :
  release_ok [ Some (0%nat, 10%nat) ] [] 99 [7] [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 7; 11 ] [ Some 1 ]
    [ RMoved O ] = false.
Proof. vm_compute. reflexivity. Qed.

(* ... nor when the copy was overwritten on the way: `local.get 0 ;
   local.set 1 ; local.get 2 ; local.set 1 ; local.get 1 ; call 7 ; end`. *)
Example nor_a_copy_overwritten_on_the_way :
  release_ok [ Some (0%nat, 10%nat) ] [] 99 [7] [ 32; 0; 33; 1; 32; 2; 33; 1; 32; 1; 16; 7; 11 ] [ Some 0 ]
    [ RMoved O ] = false.
Proof. vm_compute. reflexivity. Qed.
