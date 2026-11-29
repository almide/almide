(* Almide trust spine — a function body run as WebAssembly runs it: the
   reference the readings of GuardPath.v are held to.

   GuardPath.v reads a PATH, a run of bytes that ends in an access, and its
   theorems are about a machine of its own (`qrun`). What ties that machine
   to a function of a module was a reading of structured control, stated in
   prose. This file gives the other side of the tie: a function body as a
   TREE (`parse` reads it from the bytes: blocks, loops and ifs nested as
   they nest), and a RUN of that tree (`run`) the way the specification runs
   one:

     - a block, a loop and an `if` run their body on a stack of their own
       (the specification's label: instructions inside a label take no value
       from outside it), and leave what their type says on the stack they
       were entered on;
     - `br l` leaves `l` blocks and goes on after the one it names, or, when
       that is a loop, starts the loop's body again;
     - `br_if`, `br_table`, `return`, `unreachable` as specified; a tail
       call (`return_call`, `return_call_indirect`) is read as the call and
       then a `return`;
     - a call takes its operands, leaves its results, and may change memory
       and the globals in ANY way (`orc`: what each call leaves is given
       from outside, and every statement is about every such giving); it
       changes no local of the caller;
     - a load reads bytes least first, a store writes them; `memory.copy`
       and `memory.fill` write bytes.

   Where the specification traps and this run does not (an address beyond
   memory's size, a division by zero), this run goes on: it has every run
   the specification has, and more. A statement about every run here is one
   about every run there. The one trap kept is `unreachable`, since a path
   reads "the arm that ends in `unreachable` did not fall through".

   The run records, per instruction it comes to, where that instruction
   stands in the body and the state it found (`trace`). So "each time control
   stands at byte p" is a statement about the events at p.

   `arrives`: structured control, as a theorem. If the instruction at byte
   `a` heads a list of the tree (`find`), then every event at a byte of that
   list or below it lies in a run of that very list from its first
   instruction: nothing comes to an instruction but through the ones before
   it in its own block.

   What is shared with GuardPath.v, and so not checked by this file: the
   table of numeric instructions (`usem`, `bsem`; an instruction not in it
   is some function of its operands, the same function each time), which
   proofs/GuardPathDiff.v holds against two engines. Not modelled: a
   function's result being its stack at the end, tables, the bits of a NaN,
   `memory.grow` beyond "memory may change", and instructions `parse` does
   not read (a body with one is not read, and nothing is said of it).

   Nothing here is trusted by the rules as they stand; GuardPathAdequate.v
   states what a judged access means against this run. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE TREE ══════════════════════════════════════════════════════════ *)

(* An instruction that is not control. *)
Inductive plain : Type :=
  | QNop
  | QGet (x : Z)
  | QSet (x : Z)
  | QTee (x : Z)
  | QGGet (g : Z)
  | QGSet (g : Z)
  | QConst (z : Z)
  | QFConst (z : Z)   (* the bits of a float constant: the same push, told apart for readers that are *)
  | QUn (op : Z)
  | QBin (op : Z)
  | QLoad (op off : Z)
  | QStore (op off : Z)
  | QDrop
  | QSelect
  | QCopy
  | QFill.

(* `pos`: the byte of the body the instruction starts at. `res`: the block
   leaves one value. `NCall`: the function called, how many operands it
   takes and how many values it leaves. `NOther`: an instruction that takes
   `np` operands, leaves `nr` values of its own and may write memory
   (`memory.size`, `memory.grow`). *)
Inductive node : Type :=
  | NPlain (pos : nat) (i : plain)
  | NBlock (pos : nat) (res : bool) (body : list node)
  | NLoop (pos : nat) (res : bool) (body : list node)
  | NIf (pos : nat) (res : bool) (has_else : bool) (thn els : list node)
  | NBr (pos : nat) (l : nat)
  | NBrIf (pos : nat) (l : nat)
  | NBrTable (pos : nat) (ls : list nat) (d : nat)
  | NReturn (pos : nat)
  | NUnreachable (pos : nat)
  | NCall (pos : nat) (x : Z) (np nr : nat)
  | NOther (pos : nat) (np nr : nat) (wm : bool).

Definition npos (n : node) : nat :=
  match n with
  | NPlain p _ | NBlock p _ _ | NLoop p _ _ | NIf p _ _ _ _ | NBr p _ | NBrIf p _
  | NBrTable p _ _ | NReturn p | NUnreachable p | NCall p _ _ _ | NOther p _ _ _ => p
  end.

(* Every byte an instruction of the tree starts at. *)
Fixpoint poss1 (n : node) : list nat :=
  match n with
  | NBlock p _ body => p :: flat_map poss1 body
  | NLoop p _ body => p :: flat_map poss1 body
  | NIf p _ _ thn els => p :: flat_map poss1 thn ++ flat_map poss1 els
  | _ => [npos n]
  end.

Definition poss (ns : list node) : list nat := flat_map poss1 ns.

(* ── from the bytes ── *)

Definition plain1 (bs : list Z) : option (plain * list Z) :=
  match bs with
  | [] => None
  | op :: r =>
      if op =? 1 then Some (QNop, r)
      else if op =? 32 then match uleb 5 r with Some (x, r') => Some (QGet x, r') | None => None end
      else if op =? 33 then match uleb 5 r with Some (x, r') => Some (QSet x, r') | None => None end
      else if op =? 34 then match uleb 5 r with Some (x, r') => Some (QTee x, r') | None => None end
      else if op =? 35 then match uleb 5 r with Some (x, r') => Some (QGGet x, r') | None => None end
      else if op =? 36 then match uleb 5 r with Some (x, r') => Some (QGSet x, r') | None => None end
      else if op =? 65 then
        match sleb 5 r with Some (z, r') => Some (QConst (z mod M32), r') | None => None end
      else if op =? 66 then
        match sleb 10 r with Some (z, r') => Some (QConst (z mod M64), r') | None => None end
      else if op =? 67 then match le_bytes 4 r with Some (z, r') => Some (QFConst z, r') | None => None end
      else if op =? 68 then match le_bytes 8 r with Some (z, r') => Some (QFConst z, r') | None => None end
      else if op =? 26 then Some (QDrop, r)
      else if op =? 27 then Some (QSelect, r)
      else if op =? 252 then
        match r with
        | 10 :: 0 :: 0 :: r' => Some (QCopy, r')
        | 11 :: 0 :: r' => Some (QFill, r')
        | s :: r' =>
            (* a saturating truncation of a float (0xfc 0 to 0xfc 7): one
               operand, one value, some function of it. Numbered past the
               one-byte instructions. *)
            if (0 <=? s) && (s <=? 7) then Some (QUn (64512 + s), r') else None
        | [] => None
        end
      else if is_un op then Some (QUn op, r)
      else if is_bin op then Some (QBin op, r)
      else if (40 <=? op) && (op <=? 53) then
        match memarg2 r with Some (off, r') => Some (QLoad op off, r') | None => None end
      else if (54 <=? op) && (op <=? 62) then
        match memarg2 r with Some (off, r') => Some (QStore op off, r') | None => None end
      else None
  end.

Fixpoint labels (n : nat) (bs : list Z) : option (list nat * list Z) :=
  match n with
  | O => Some ([], bs)
  | S k =>
      match uleb 5 bs with
      | Some (l, r) =>
          match labels k r with
          | Some (ls, r') => Some (Z.to_nat l :: ls, r')
          | None => None
          end
      | None => None
      end
  end.

(* What closed a list of instructions: an `end`, an `else`, or the bytes
   ran out. *)
Inductive pstop : Type := TEnd | TElse | TEof.

(* `sig`: what a function takes and leaves; `tsig`: the same for a type
   index (`call_indirect`). A block type other than "nothing" or one number
   is not read.

   The next position is written as the instruction's length ADDED ON TOP of
   this one (`n + pos`, `S (S pos)`), never the other way round: a position
   is a unary number, and built on the one before it the positions of a
   whole body take as much room as the body is long, not as the sum of all
   of them. *)
Fixpoint parse (sig tsig : Z -> option (nat * nat)) (fuel : nat) (bs : list Z) (pos : nat)
  : option (list node * pstop * list Z * nat) :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | [] => Some ([], TEof, [], pos)
      | op :: r =>
          let more (n : node) (r' : list Z) :=
            match parse sig tsig f r' ((length bs - length r') + pos) with
            | Some (ns, st, r2, p2) => Some (n :: ns, st, r2, p2)
            | None => None
            end in
          if op =? 11 then Some ([], TEnd, r, S pos)
          else if op =? 5 then Some ([], TElse, r, S pos)
          else if (op =? 2) || (op =? 3) then
            match r with
            | bt :: r1 =>
                if (bt =? 64) || is_val bt then
                  match parse sig tsig f r1 (S (S pos)) with
                  | Some (body, TEnd, r2, p2) =>
                      match parse sig tsig f r2 p2 with
                      | Some (ns, st, r3, p3) =>
                          Some ((if op =? 2 then NBlock pos (is_val bt) body
                                 else NLoop pos (is_val bt) body) :: ns, st, r3, p3)
                      | None => None
                      end
                  | _ => None
                  end
                else None
            | [] => None
            end
          else if op =? 4 then
            match r with
            | bt :: r1 =>
                if (bt =? 64) || is_val bt then
                  match parse sig tsig f r1 (S (S pos)) with
                  | Some (thn, TEnd, r2, p2) =>
                      match parse sig tsig f r2 p2 with
                      | Some (ns, st, r3, p3) => Some (NIf pos (is_val bt) false thn [] :: ns, st, r3, p3)
                      | None => None
                      end
                  | Some (thn, TElse, r2, p2) =>
                      match parse sig tsig f r2 p2 with
                      | Some (els, TEnd, r3, p3) =>
                          match parse sig tsig f r3 p3 with
                          | Some (ns, st, r4, p4) => Some (NIf pos (is_val bt) true thn els :: ns, st, r4, p4)
                          | None => None
                          end
                      | _ => None
                      end
                  | _ => None
                  end
                else None
            | [] => None
            end
          else if op =? 12 then
            match uleb 5 r with Some (l, r') => more (NBr pos (Z.to_nat l)) r' | None => None end
          else if op =? 13 then
            match uleb 5 r with Some (l, r') => more (NBrIf pos (Z.to_nat l)) r' | None => None end
          else if op =? 14 then
            match uleb 5 r with
            | Some (n, r1) =>
                if (0 <=? n) && (n <=? Z.of_nat (length r1)) then
                  match labels (Z.to_nat n) r1 with
                  | Some (ls, r2) =>
                      match uleb 5 r2 with
                      | Some (d, r3) => more (NBrTable pos ls (Z.to_nat d)) r3
                      | None => None
                      end
                  | None => None
                  end
                else None
            | None => None
            end
          else if op =? 15 then more (NReturn pos) r
          else if op =? 0 then more (NUnreachable pos) r
          else if op =? 16 then
            match uleb 5 r with
            | Some (x, r') =>
                match sig x with
                | Some (np, nr) => more (NCall pos x np nr) r'
                | None => None
                end
            | None => None
            end
          else if op =? 17 then
            match uleb 5 r with
            | Some (y, r1) =>
                match uleb 5 r1 with
                | Some (_, r') =>
                    match tsig y with
                    | Some (np, nr) => more (NCall pos (-1 - y) (S np) nr) r'
                    | None => None
                    end
                | None => None
                end
            | None => None
            end
          else if op =? 18 then
            (* `return_call x`: a call, then a `return` (given the byte after
               the opcode, which starts no instruction) *)
            match uleb 5 r with
            | Some (x, r') =>
                match sig x with
                | Some (np, nr) =>
                    match more (NReturn (S pos)) r' with
                    | Some (ns, st, r2, p2) => Some (NCall pos x np nr :: ns, st, r2, p2)
                    | None => None
                    end
                | None => None
                end
            | None => None
            end
          else if op =? 19 then
            match uleb 5 r with
            | Some (y, r1) =>
                match uleb 5 r1 with
                | Some (_, r') =>
                    match tsig y with
                    | Some (np, nr) =>
                        match more (NReturn (S pos)) r' with
                        | Some (ns, st, r2, p2) => Some (NCall pos (-1 - y) (S np) nr :: ns, st, r2, p2)
                        | None => None
                        end
                    | None => None
                    end
                | None => None
                end
            | None => None
            end
          else if op =? 63 then
            match r with
            | z :: r' => if z =? 0 then more (NOther pos 0 1 false) r' else None
            | [] => None
            end
          else if op =? 64 then
            match r with
            | z :: r' => if z =? 0 then more (NOther pos 1 1 true) r' else None
            | [] => None
            end
          else
            match plain1 bs with
            | Some (i, r') => more (NPlain pos i) r'
            | None => None
            end
      end
  end.

(* A function body: its instructions, closed by its own `end`, and nothing
   after. *)
Definition parse_body (sig tsig : Z -> option (nat * nat)) (body : list Z) : option (list node) :=
  match parse sig tsig (S (length body)) body O with
  | Some (ns, TEnd, [], _) => Some ns
  | _ => None
  end.

(* The list of the tree headed by the instruction at byte `a`: that
   instruction and the ones after it in its block. *)
Fixpoint find (fuel : nat) (a : nat) (ns : list node) : option (list node) :=
  match fuel with
  | O => None
  | S f =>
      match ns with
      | [] => None
      | n :: r =>
          if Nat.eqb (npos n) a then Some ns
          else
            match (match n with
                   | NBlock _ _ body => find f a body
                   | NLoop _ _ body => find f a body
                   | NIf _ _ _ thn els =>
                       match find f a thn with
                       | Some s => Some s
                       | None => find f a els
                       end
                   | _ => None
                   end) with
            | Some s => Some s
            | None => find f a r
            end
      end
  end.

(* ══ THE RUN ═══════════════════════════════════════════════════════════ *)

(* The locals, the stack of the block now running, memory byte by byte, the
   globals, and how many calls have returned. *)
Record cst : Type := mkC {
  cloc : Z -> Z;
  cstk : list Z;
  cmem : Z -> Z;
  cglo : Z -> Z;
  cev : nat
}.

(* What call number `k` left: memory, the globals, and its results. *)
Record orc : Type := mkO {
  omem : nat -> Z -> Z;
  oglo : nat -> Z -> Z;
  oval : nat -> nat -> Z
}.

Definition with_stk (s : cst) (st : list Z) : cst :=
  mkC (cloc s) st (cmem s) (cglo s) (cev s).

(* ── memory, byte by byte ── *)

Definition mbyte (m : Z -> Z) (a : Z) : Z := m a mod 256.

Fixpoint mle (m : Z -> Z) (n : nat) (a : Z) : Z :=
  match n with
  | O => 0
  | S k => mbyte m a + 256 * mle m k (a + 1)
  end.

(* The `bits` low bits of `v`, read as a signed number, in a value of `w`. *)
Definition msx (bits v w : Z) : Z :=
  if v <? 2 ^ (bits - 1) then v else (v - 2 ^ bits) mod w.

(* What each load opcode reads at an effective address. A float is its bits
   (as a float constant is, `QFConst`): a float load reads the bytes as they
   are, so that a float loaded and stored again carries them. *)
Definition mload (m : Z -> Z) (op a : Z) : Z :=
  if op =? 40 then mle m 4 a
  else if op =? 41 then mle m 8 a
  else if op =? 42 then mle m 4 a
  else if op =? 43 then mle m 8 a
  else if op =? 44 then msx 8 (mle m 1 a) M32
  else if op =? 45 then mle m 1 a
  else if op =? 46 then msx 16 (mle m 2 a) M32
  else if op =? 47 then mle m 2 a
  else if op =? 48 then msx 8 (mle m 1 a) M64
  else if op =? 49 then mle m 1 a
  else if op =? 50 then msx 16 (mle m 2 a) M64
  else if op =? 51 then mle m 2 a
  else if op =? 52 then msx 32 (mle m 4 a) M64
  else if op =? 53 then mle m 4 a
  else 0.

Lemma mbyte_range : forall m a, 0 <= mbyte m a < 256.
Proof. intros m a. unfold mbyte. apply Z.mod_pos_bound. lia. Qed.

(* A 32-bit load reads a 32-bit number. *)
Lemma mload32_range : forall m a, 0 <= mload m 40 a < M32.
Proof.
  intros m a. unfold mload. change (40 =? 40) with true. cbv iota. cbn [mle].
  pose proof (mbyte_range m a).
  pose proof (mbyte_range m (a + 1)).
  pose proof (mbyte_range m (a + 1 + 1)).
  pose proof (mbyte_range m (a + 1 + 1 + 1)).
  unfold M32. lia.
Qed.

Definition mstore (m : Z -> Z) (w a v : Z) : Z -> Z :=
  fun x => if (a <=? x) && (x <? a + w) then (v / 256 ^ (x - a)) mod 256 else m x.

Definition mcopy (m : Z -> Z) (d s n : Z) : Z -> Z :=
  fun x => if (d <=? x) && (x <? d + n) then m (s + (x - d)) else m x.

Definition mfill (m : Z -> Z) (d v n : Z) : Z -> Z :=
  fun x => if (d <=? x) && (x <? d + n) then v mod 256 else m x.

Section Run.

(* The numeric instructions outside GuardPath.v's table: some function of
   their operands, the same in both machines. *)
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* What every call leaves. *)
Variable O : orc.

Definition pstep1 (i : plain) (s : cst) : option cst :=
  let put st := Some (with_stk s st) in
  match i with
  | QNop => Some s
  | QGet x => put (cloc s x :: cstk s)
  | QSet x =>
      match cstk s with
      | a :: r => Some (mkC (upd_loc (cloc s) x a) r (cmem s) (cglo s) (cev s))
      | [] => None
      end
  | QTee x =>
      match cstk s with
      | a :: r => Some (mkC (upd_loc (cloc s) x a) (a :: r) (cmem s) (cglo s) (cev s))
      | [] => None
      end
  | QGGet g => put (cglo s g :: cstk s)
  | QGSet g =>
      match cstk s with
      | a :: r => Some (mkC (cloc s) r (cmem s) (upd_loc (cglo s) g a) (cev s))
      | [] => None
      end
  | QConst z => put (z :: cstk s)
  | QFConst z => put (z :: cstk s)
  | QUn op =>
      match cstk s with
      | a :: r => put (usem uo (uop_of op) a :: r)
      | [] => None
      end
  | QBin op =>
      match cstk s with
      | b :: a :: r => put (bsem bo (bop_of op) a b :: r)
      | _ => None
      end
  | QLoad op off =>
      match cstk s with
      | a :: r => put (mload (cmem s) op (u32 a + off) :: r)
      | [] => None
      end
  | QStore op off =>
      match cstk s with
      | v :: a :: r =>
          Some (mkC (cloc s) r
                    (mstore (cmem s) (match width op with Some w => w | None => 0 end) (u32 a + off) v)
                    (cglo s) (cev s))
      | _ => None
      end
  | QDrop =>
      match cstk s with
      | _ :: r => put r
      | [] => None
      end
  | QSelect =>
      match cstk s with
      | c :: b :: a :: r => put ((if u32 c =? 0 then b else a) :: r)
      | _ => None
      end
  | QCopy =>
      match cstk s with
      | n :: sr :: d :: r =>
          Some (mkC (cloc s) r (mcopy (cmem s) (u32 d) (u32 sr) (u32 n)) (cglo s) (cev s))
      | _ => None
      end
  | QFill =>
      match cstk s with
      | n :: v :: d :: r =>
          Some (mkC (cloc s) r (mfill (cmem s) (u32 d) v (u32 n)) (cglo s) (cev s))
      | _ => None
      end
  end.

(* How a list of instructions ends: at its end, in a branch that leaves `l`
   blocks more, in a `return`, in a trap (or in an instruction with too few
   operands, which no validated body has), or with the fuel spent. *)
Inductive outcome : Type :=
  | ONext (s : cst)
  | OBr (l : nat) (s : cst)
  | ORet (s : cst)
  | OTrap
  | OFuel.

Definition arity (res : bool) : nat := if res then 1%nat else 0%nat.

(* Leaving a block that leaves `res` values and was entered on the stack
   `outer`: at its end, or by a branch to it. *)
Definition leave_at (res : bool) (outer : list Z) (s' : cst) : outcome :=
  if (arity res <=? length (cstk s'))%nat
  then ONext (with_stk s' (firstn (arity res) (cstk s') ++ outer))
  else OTrap.

Definition leave (res : bool) (outer : list Z) (o : outcome) : outcome :=
  match o with
  | ONext s' => leave_at res outer s'
  | OBr 0%nat s' => leave_at res outer s'
  | OBr (S l) s' => OBr l s'
  | o' => o'
  end.

Definition results (nr k : nat) : list Z := map (oval O k) (seq 0 nr).

Definition trace : Type := list (nat * cst).

(* One instruction, given how a list runs (`rec`). *)
Definition node_run (rec : list node -> cst -> trace * outcome) (n : node) (s : cst)
  : trace * outcome :=
  match n with
  | NPlain pos i =>
      ([(pos, s)], match pstep1 i s with Some s' => ONext s' | None => OTrap end)
  | NBlock pos res body =>
      let '(t, o) := rec body (with_stk s []) in
      ((pos, s) :: t, leave res (cstk s) o)
  | NLoop pos res body =>
      let '(t, o) := rec body (with_stk s []) in
      match o with
      | OBr 0%nat s' =>
          (* a branch to the loop: its body again, on the stack the loop was entered on *)
          let '(t', o') := rec [NLoop pos res body] (with_stk s' (cstk s)) in
          ((pos, s) :: t ++ t', o')
      | _ => ((pos, s) :: t, leave res (cstk s) o)
      end
  | NIf pos res _ thn els =>
      match cstk s with
      | c :: st =>
          let '(t, o) := rec (if u32 c =? 0 then els else thn) (with_stk s []) in
          ((pos, s) :: t, leave res st o)
      | [] => ([(pos, s)], OTrap)
      end
  | NBr pos l => ([(pos, s)], OBr l s)
  | NBrIf pos l =>
      match cstk s with
      | c :: st => ([(pos, s)], if u32 c =? 0 then ONext (with_stk s st) else OBr l (with_stk s st))
      | [] => ([(pos, s)], OTrap)
      end
  | NBrTable pos ls d =>
      match cstk s with
      | c :: st => ([(pos, s)], OBr (nth (Z.to_nat (u32 c)) ls d) (with_stk s st))
      | [] => ([(pos, s)], OTrap)
      end
  | NReturn pos => ([(pos, s)], ORet s)
  | NUnreachable pos => ([(pos, s)], OTrap)
  | NCall pos _ np nr =>
      ([(pos, s)],
       if (np <=? length (cstk s))%nat then
         ONext (mkC (cloc s) (results nr (cev s) ++ skipn np (cstk s))
                    (omem O (cev s)) (oglo O (cev s)) (S (cev s)))
       else OTrap)
  | NOther pos np nr wm =>
      ([(pos, s)],
       if (np <=? length (cstk s))%nat then
         ONext (mkC (cloc s) (results nr (cev s) ++ skipn np (cstk s))
                    (if wm then omem O (cev s) else cmem s) (cglo s) (S (cev s)))
       else OTrap)
  end.

Fixpoint run (fuel : nat) (ns : list node) (s : cst) : trace * outcome :=
  match fuel with
  | 0%nat => ([], OFuel)
  | S f =>
      match ns with
      | [] => ([], ONext s)
      | n :: r =>
          let '(t1, o1) := node_run (run f) n s in
          match o1 with
          | ONext s' => let '(t2, o2) := run f r s' in (t1 ++ t2, o2)
          | _ => (t1, o1)
          end
      end
  end.

(* ══ WHERE AN EVENT CAN COME FROM ══════════════════════════════════════ *)

(* An event of a run is at an instruction of the list run. *)
Lemma trace_poss : forall fuel ns s tr o,
  run fuel ns s = (tr, o) ->
  forall p x, In (p, x) tr -> In p (poss ns).
Proof.
  induction fuel as [|f IH]; intros ns s tr o Hr p x Hin; cbn [run] in Hr.
  - injection Hr as <- <-. destruct Hin.
  - destruct ns as [|n r].
    + injection Hr as <- <-. destruct Hin.
    + destruct (node_run (run f) n s) as [t1 o1] eqn:E1.
      assert (H1 : forall q y, In (q, y) t1 -> In q (poss1 n)).
      { clear Hr Hin. intros q y Hq.
        destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                      | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; cbn [node_run] in E1.
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
        - destruct (run f body (with_stk s [])) as [t o'] eqn:Eb. injection E1 as <- _.
          cbn [poss1]. destruct Hq as [Hq | Hq].
          + injection Hq as <- _. left. reflexivity.
          + right. exact (IH body _ t o' Eb q y Hq).
        - destruct (run f body (with_stk s [])) as [t o'] eqn:Eb.
          assert (Hbody : forall q' y', In (q', y') t -> In q' (poss1 (NLoop pos res body))).
          { intros q' y' Hq'. cbn [poss1]. right. exact (IH body _ t o' Eb q' y' Hq'). }
          destruct o' as [s' | [|l] s' | s' | |].
          + injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * exact (Hbody q y Hq).
          + destruct (run f [NLoop pos res body] (with_stk s' (cstk s))) as [t' o''] eqn:Er.
            injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * apply in_app_or in Hq. destruct Hq as [Hq | Hq].
              -- exact (Hbody q y Hq).
              -- pose proof (IH _ _ t' o'' Er q y Hq) as Hp.
                 unfold poss in Hp. cbn [flat_map] in Hp. rewrite app_nil_r in Hp. exact Hp.
          + injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * exact (Hbody q y Hq).
          + injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * exact (Hbody q y Hq).
          + injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * exact (Hbody q y Hq).
          + injection E1 as <- _. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * exact (Hbody q y Hq).
        - destruct (cstk s) as [|c st].
          + injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
          + destruct (run f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o'] eqn:Eb.
            injection E1 as <- _. cbn [poss1]. destruct Hq as [Hq | Hq].
            * injection Hq as <- _. left. reflexivity.
            * right. apply in_or_app.
              pose proof (IH _ _ t o' Eb q y Hq) as Hp.
              destruct (u32 c =? 0); [right | left]; exact Hp.
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
        - destruct (cstk s) as [|c st]; injection E1 as <- _;
            (destruct Hq as [Hq | []]; injection Hq as <- _; left; reflexivity).
        - destruct (cstk s) as [|c st]; injection E1 as <- _;
            (destruct Hq as [Hq | []]; injection Hq as <- _; left; reflexivity).
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity.
        - injection E1 as <- _. destruct Hq as [Hq | []]. injection Hq as <- _. left. reflexivity. }
      unfold poss. cbn [flat_map]. apply in_or_app.
      destruct o1 as [s' | l s' | s' | |];
        try (injection Hr as <- <-; left; exact (H1 p x Hin)).
      destruct (run f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
      apply in_app_or in Hin. destruct Hin as [Hin | Hin].
      * left. exact (H1 p x Hin).
      * right. exact (IH r s' t2 o2 E2 p x Hin).
Qed.

(* The same for one instruction. *)
Lemma node_trace_poss : forall f n s t o,
  node_run (run f) n s = (t, o) -> forall q y, In (q, y) t -> In q (poss1 n).
Proof.
  intros f n s t o E q y Hq.
  assert (H : exists tr o', run (S f) [n] s = (tr, o') /\ incl t tr).
  { cbn [run]. rewrite E.
    destruct o as [s' | l s' | s' | |].
    - destruct (run f [] s') as [t2 o2]. exists (t ++ t2), o2.
      split; [reflexivity | apply incl_appl, incl_refl].
    - eexists. eexists. split; [reflexivity | apply incl_refl].
    - eexists. eexists. split; [reflexivity | apply incl_refl].
    - eexists. eexists. split; [reflexivity | apply incl_refl].
    - eexists. eexists. split; [reflexivity | apply incl_refl]. }
  destruct H as (tr & o' & Hr & Hi).
  pose proof (trace_poss (S f) [n] s tr o' Hr q y (Hi _ Hq)) as Hp.
  unfold poss in Hp. cbn [flat_map] in Hp. rewrite app_nil_r in Hp. exact Hp.
Qed.

(* An instruction's first event is itself, in the state it was come to. *)
Lemma node_trace_head : forall rec n s t o,
  node_run rec n s = (t, o) -> exists t', t = (npos n, s) :: t'.
Proof.
  intros rec n s t o E.
  destruct n; cbn [node_run npos] in *;
    repeat match type of E with
           | match ?x with _ => _ end = _ => destruct x eqn:?
           end;
    injection E as <- _; eexists; reflexivity.
Qed.

Lemma run_trace_head : forall f n r s tr o,
  run (S f) (n :: r) s = (tr, o) -> exists t', tr = (npos n, s) :: t'.
Proof.
  intros f n r s tr o Hr. cbn [run] in Hr.
  destruct (node_run (run f) n s) as [t1 o1] eqn:E1.
  destruct (node_trace_head _ _ _ _ _ E1) as (t' & ->).
  destruct o1 as [s' | l s' | s' | |]; try (injection Hr as <- _; eexists; reflexivity).
  destruct (run f r s') as [t2 o2]. injection Hr as <- _. eexists. reflexivity.
Qed.

End Run.

(* ══ STRUCTURED CONTROL ════════════════════════════════════════════════ *)

Lemma nodup_app_disj : forall (A : Type) (l1 l2 : list A) (x : A),
  NoDup (l1 ++ l2) -> In x l1 -> In x l2 -> False.
Proof.
  intros A l1. induction l1 as [|y r IH]; intros l2 x Hn H1 H2; [destruct H1 |].
  cbn [app] in Hn. inversion Hn as [|y' r' Hny Hnr]; subst.
  destruct H1 as [-> | H1].
  - apply Hny. apply in_or_app. right. exact H2.
  - exact (IH l2 x Hnr H1 H2).
Qed.

(* The list `find` gives is part of the tree it was looked for in. *)
Lemma find_poss : forall fuel a ns suf,
  find fuel a ns = Some suf -> incl (poss suf) (poss ns).
Proof.
  induction fuel as [|f IH]; intros a ns suf H; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  destruct (Nat.eqb (npos n) a).
  - injection H as <-. apply incl_refl.
  - unfold poss. cbn [flat_map]. intros x Hx. apply in_or_app.
    destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try (right; exact (IH a r suf H x Hx)).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. left. cbn [poss1]. right. exact (IH a body suf Eb x Hx).
      * right. exact (IH a r suf H x Hx).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. left. cbn [poss1]. right. exact (IH a body suf Eb x Hx).
      * right. exact (IH a r suf H x Hx).
    + destruct (find f a thn) as [s0|] eqn:Et.
      * injection H as ->. left. cbn [poss1]. right. apply in_or_app. left.
        exact (IH a thn suf Et x Hx).
      * destruct (find f a els) as [s1|] eqn:Ee.
        -- injection H as ->. left. cbn [poss1]. right. apply in_or_app. right.
           exact (IH a els suf Ee x Hx).
        -- right. exact (IH a r suf H x Hx).
Qed.

Section Arrives.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* Nothing comes to an instruction but through the ones before it in its own
   block. `suf` is the list headed by the instruction at byte `a`; an event
   of a run of the whole tree at a byte of `suf` (or below it) is an event of
   a run of `suf` itself, from its first instruction, and that run's events
   are all events of the whole run. Bytes name instructions: no two
   instructions of the tree start at one byte (`NoDup`). *)
Theorem arrives : forall fuel ns s tr o,
  run uo bo O fuel ns s = (tr, o) ->
  NoDup (poss ns) ->
  forall ff a suf, find ff a ns = Some suf ->
  forall p x, In (p, x) tr -> In p (poss suf) ->
  exists fuel' sa tr' o',
    run uo bo O fuel' suf sa = (tr', o')
    /\ In (p, x) tr'
    /\ hd_error tr' = Some (a, sa)
    /\ incl tr' tr.
Proof.
  induction fuel as [|f IH]; intros ns s tr o Hr Hnd ff a suf Hf p x Hin Hp; cbn [run] in Hr.
  - injection Hr as <- <-. destruct Hin.
  - destruct ns as [|n r].
    + injection Hr as <- <-. destruct Hin.
    + destruct ff as [|ff']; [discriminate Hf |]. cbn [find] in Hf.
      destruct (Nat.eqb (npos n) a) eqn:Ea.
      * (* the list itself *)
        injection Hf as <-. apply Nat.eqb_eq in Ea.
        assert (Hrun : run uo bo O (S f) (n :: r) s = (tr, o)) by (cbn [run]; exact Hr).
        destruct (run_trace_head uo bo O f n r s tr o Hrun) as (t' & Et).
        exists (S f), s, tr, o. split; [exact Hrun |]. split; [exact Hin |].
        split; [rewrite Et, Ea; reflexivity | apply incl_refl].
      * destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
        unfold poss in Hnd. cbn [flat_map] in Hnd.
        pose proof (NoDup_app_remove_r _ _ Hnd) as Hn1.
        pose proof (NoDup_app_remove_l _ _ Hnd) as Hnr.
        (* an event of the instructions after `n` *)
        assert (Hrest : find ff' a r = Some suf ->
                        exists fuel' sa tr' o',
                          run uo bo O fuel' suf sa = (tr', o')
                          /\ In (p, x) tr' /\ hd_error tr' = Some (a, sa) /\ incl tr' tr).
        { intro Hfr.
          pose proof (find_poss ff' a r suf Hfr p Hp) as Hpr.
          destruct o1 as [s' | l s' | s' | |];
            try (injection Hr as <- <-; exfalso;
                 exact (nodup_app_disj _ _ _ p Hnd (node_trace_poss uo bo O f n s t1 _ E1 p x Hin) Hpr)).
          destruct (run uo bo O f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
          apply in_app_or in Hin. destruct Hin as [Hin | Hin].
          - exfalso.
            exact (nodup_app_disj _ _ _ p Hnd (node_trace_poss uo bo O f n s t1 _ E1 p x Hin) Hpr).
          - destruct (IH r s' t2 o2 E2 Hnr ff' a suf Hfr p x Hin Hp) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
            exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
            apply incl_appr. exact R4. }
        (* an event below `n`: it is one of `n`'s own events *)
        assert (Hmine : In p (poss1 n) -> In (p, x) t1 /\ incl t1 tr).
        { intro Hpn.
          destruct o1 as [s' | l s' | s' | |];
            try (injection Hr as <- <-; split; [exact Hin | apply incl_refl]).
          destruct (run uo bo O f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
          split; [| apply incl_appl, incl_refl].
          apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [exact Hin |].
          exfalso. exact (nodup_app_disj _ _ _ p Hnd Hpn (trace_poss uo bo O f r s' t2 o2 E2 p x Hin)). }
        destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                      | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
          try exact (Hrest Hf).
        -- (* a block *)
           destruct (find ff' a body) as [s0|] eqn:Eb; [| exact (Hrest Hf)].
           injection Hf as ->.
           pose proof (find_poss ff' a body suf Eb p Hp) as Hpb.
           cbn [poss1] in Hn1, Hmine. inversion Hn1 as [|q l' Hq Hnb]; subst.
           destruct (Hmine (or_intror Hpb)) as [Hin1 Hi1].
           cbn [node_run] in E1.
           destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Erb. injection E1 as <- _.
           destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
           destruct (IH body _ t ob Erb Hnb ff' a suf Eb p x Hin1 Hp) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
           exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
           intros e He. apply Hi1. right. exact (R4 e He).
        -- (* a loop *)
           destruct (find ff' a body) as [s0|] eqn:Eb; [| exact (Hrest Hf)].
           injection Hf as ->.
           pose proof (find_poss ff' a body suf Eb p Hp) as Hpb.
           assert (Hn1' := Hn1).
           cbn [poss1] in Hn1, Hmine. inversion Hn1 as [|q l' Hq Hnb]; subst.
           destruct (Hmine (or_intror Hpb)) as [Hin1 Hi1].
           cbn [node_run] in E1.
           destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Erb.
           assert (Hbody : In (p, x) t ->
                           exists fuel' sa tr' o',
                             run uo bo O fuel' suf sa = (tr', o')
                             /\ In (p, x) tr' /\ hd_error tr' = Some (a, sa) /\ incl tr' t).
           { intro Ht. exact (IH body _ t ob Erb Hnb ff' a suf Eb p x Ht Hp). }
           destruct ob as [s' | [|l] s' | s' | |].
           ++ injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
              exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
              intros e He. apply Hi1. right. exact (R4 e He).
           ++ (* the loop's body again *)
              destruct (run uo bo O f [NLoop pos res body] (with_stk s' (cstk s))) as [t' o''] eqn:Er.
              injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              apply in_app_or in Hin1. destruct Hin1 as [Hin1 | Hin1].
              ** destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
                 exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
                 intros e He. apply Hi1. right. apply in_or_app. left. exact (R4 e He).
              ** assert (Hf1 : find (S ff') a [NLoop pos res body] = Some suf).
                 { cbn [find]. rewrite Ea, Eb. reflexivity. }
                 assert (Hnd1 : NoDup (poss [NLoop pos res body])).
                 { unfold poss. cbn [flat_map]. rewrite app_nil_r. exact Hn1'. }
                 destruct (IH _ _ t' o'' Er Hnd1 (S ff') a suf Hf1 p x Hin1 Hp)
                   as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
                 exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
                 intros e He. apply Hi1. right. apply in_or_app. right. exact (R4 e He).
           ++ injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
              exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
              intros e He. apply Hi1. right. exact (R4 e He).
           ++ injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
              exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
              intros e He. apply Hi1. right. exact (R4 e He).
           ++ injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
              exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
              intros e He. apply Hi1. right. exact (R4 e He).
           ++ injection E1 as <- _.
              destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
              destruct (Hbody Hin1) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
              exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
              intros e He. apply Hi1. right. exact (R4 e He).
        -- (* an `if` *)
           cbn [poss1] in Hn1, Hmine. inversion Hn1 as [|q l' Hq Hnb]; subst.
           pose proof (NoDup_app_remove_r _ _ Hnb) as Hnt.
           pose proof (NoDup_app_remove_l _ _ Hnb) as Hne.
           assert (Harm : forall arm, (arm = thn \/ arm = els) ->
                          find ff' a arm = Some suf ->
                          exists fuel' sa tr' o',
                            run uo bo O fuel' suf sa = (tr', o')
                            /\ In (p, x) tr' /\ hd_error tr' = Some (a, sa) /\ incl tr' tr).
           { intros arm Harm Hfa.
             pose proof (find_poss ff' a arm suf Hfa p Hp) as Hpa.
             assert (Hpn : In p (flat_map poss1 thn ++ flat_map poss1 els)).
             { apply in_or_app. destruct Harm as [-> | ->]; [left | right]; exact Hpa. }
             destruct (Hmine (or_intror Hpn)) as [Hin1 Hi1].
             cbn [node_run] in E1.
             destruct (cstk s) as [|c st].
             - injection E1 as <- _. destruct Hin1 as [Hin1 | []].
               injection Hin1 as -> _. contradiction.
             - destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Erb.
               injection E1 as <- _.
               destruct Hin1 as [Hin1 | Hin1]; [injection Hin1 as -> _; contradiction |].
               pose proof (trace_poss uo bo O f _ _ t ob Erb p x Hin1) as Hpt.
               assert (Hsame : (if u32 c =? 0 then els else thn) = arm).
               { destruct (u32 c =? 0); destruct Harm as [-> | ->]; try reflexivity; exfalso.
                 - exact (nodup_app_disj _ _ _ p Hnb Hpa Hpt).
                 - exact (nodup_app_disj _ _ _ p Hnb Hpt Hpa). }
               rewrite Hsame in Erb.
               assert (Hna : NoDup (poss arm)) by (destruct Harm as [-> | ->]; assumption).
               destruct (IH arm _ t ob Erb Hna ff' a suf Hfa p x Hin1 Hp) as (fu & sa & tr' & o' & R1 & R2 & R3 & R4).
               exists fu, sa, tr', o'. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 |].
               intros e He. apply Hi1. right. exact (R4 e He). }
           destruct (find ff' a thn) as [s0|] eqn:Et.
           ++ injection Hf as ->. exact (Harm thn (or_introl eq_refl) Et).
           ++ destruct (find ff' a els) as [s1|] eqn:Ee.
              ** injection Hf as ->. exact (Harm els (or_intror eq_refl) Ee).
              ** exact (Hrest Hf).
Qed.

End Arrives.

Print Assumptions arrives.
