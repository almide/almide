(* Almide trust spine — where the allocator writes, in every run of its tree.

   Every theorem about a function's writes so far takes what a call of the
   allocator changes as a PREMISE (it leaves the bytes asked about as it
   found them). This file says it of the allocator's own tree in the
   reference run (GuardWasmRef.v's `run`), for the runs that make no call,
   grow no memory and enter no loop:

     `wild`           the bytes of a tree at which a call, a `memory.grow` or
                      a loop stands;
     `alloc_writes`   of a tree: in every run of it, from any state, under
                      any meaning of the numeric instructions outside
                      GuardPath.v's table, that comes to none of those bytes
                      -- so not to the out-of-memory exit (two calls), not to
                      the growing of memory, not to the walk of the large
                      free list -- the state the run ends in has a value on
                      top of its stack, and every byte is then what it was at
                      the start, except
                        the twelve bytes at that value (the header of the
                        block returned), and the bytes 48..99 (the thirteen
                        list heads);
     `alloc_auto`     the one proof script that shows it of a tree: the tree
                      is run an instruction at a time, both ways at each
                      `if`. The allocator's body differs from module to
                      module (the address of its out-of-memory message, what
                      its exit calls, the number of the heap's global), so
                      the theorem is shown module by module, of the tree the
                      kernel reads off the module's bytes;
     `alloc_probe_writes`
                      it for the body StructuralDecode.v lists.

   What it does NOT say. Nothing of a run that calls the exit, grows memory,
   or takes the large list (that path walks the list in memory). That the
   block returned is free, or large enough: StructuralAlloc.v's theorems are
   about that, on their own semantics, not tied to this one. And the
   reference run is this spine's own account of an instruction. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun.
From AlmideTrust Require StructuralDecode.
Import ListNotations.
Open Scope Z_scope.

(* The bytes at which a call, an instruction that may write memory of its
   own (`memory.grow`) or a loop stands. *)
Fixpoint wild1 (n : node) : list nat :=
  match n with
  | NBlock _ _ body => flat_map wild1 body
  | NLoop p _ body => p :: flat_map wild1 body
  | NIf _ _ _ thn els => flat_map wild1 thn ++ flat_map wild1 els
  | NCall p _ _ _ => [p]
  | NOther p _ _ true => [p]
  | _ => []
  end.

Definition wild (ns : list node) : list nat := flat_map wild1 ns.

(* ══ A RUN, AN INSTRUCTION AT A TIME ═══════════════════════════════════ *)

Section Steps.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The bytes a tame run comes to none of. *)
Variable W : list nat.

Definition tame (t : trace) : Prop := forall q y, In (q, y) t -> ~ In q W.

Definition holds (QN QR : cst -> Prop) (QB : nat -> cst -> Prop) (o : outcome) : Prop :=
  match o with
  | ONext s => QN s
  | ORet s => QR s
  | OBr l s => QB l s
  | OTrap | OFuel => True
  end.

(* Run from `x`, the list `ns` ends -- if it ends and the run is tame -- in a
   state `QN` holds of (at its end), `QR` (in a `return`) or `QB` (in a
   branch out of it). *)
Definition KQ (f : nat) (ns : list node) (x : cst)
  (QN QR : cst -> Prop) (QB : nat -> cst -> Prop) : Prop :=
  forall t o, run uo bo O f ns x = (t, o) -> tame t -> holds QN QR QB o.

Lemma run_cons : forall f n r s,
  run uo bo O (S f) (n :: r) s
  = (let '(t1, o1) := node_run uo bo O (run uo bo O f) n s in
     match o1 with
     | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
     | _ => (t1, o1)
     end).
Proof. reflexivity. Qed.

(* A list's run comes to its first instruction. *)
Lemma node_head : forall f n s t o,
  node_run uo bo O (run uo bo O f) n s = (t, o) -> In (npos n, s) t.
Proof.
  intros f n s t o H.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; cbn [node_run npos] in *.
  - injection H as <- _. left. reflexivity.
  - destruct (run uo bo O f body (with_stk s [])) as [tb ob]. injection H as <- _. left. reflexivity.
  - destruct (run uo bo O f body (with_stk s [])) as [tb ob].
    destruct ob as [s' | [|l] s' | s' | |]; try (injection H as <- _; left; reflexivity).
    destruct (run uo bo O f [NLoop pos res body] (with_stk s' (cstk s))) as [t' o'].
    injection H as <- _. left. reflexivity.
  - destruct (cstk s) as [|c st]; [injection H as <- _; left; reflexivity |].
    destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob].
    injection H as <- _. left. reflexivity.
  - injection H as <- _. left. reflexivity.
  - destruct (cstk s) as [|c st]; injection H as <- _; left; reflexivity.
  - destruct (cstk s) as [|c st]; injection H as <- _; left; reflexivity.
  - injection H as <- _. left. reflexivity.
  - injection H as <- _. left. reflexivity.
  - injection H as <- _. left. reflexivity.
  - injection H as <- _. left. reflexivity.
Qed.

Lemma run_head : forall f n r s t o,
  run uo bo O (S f) (n :: r) s = (t, o) -> In (npos n, s) t.
Proof.
  intros f n r s t o H. rewrite run_cons in H.
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
  pose proof (node_head f n s t1 o1 E1) as Hin.
  destruct o1 as [s' | l s' | s' | |]; try (injection H as <- _; exact Hin).
  destruct (run uo bo O f r s') as [t2 o2]. injection H as <- _.
  apply in_or_app. left. exact Hin.
Qed.

Lemma KQ_zero : forall ns x QN QR QB, KQ 0 ns x QN QR QB.
Proof. intros ns x QN QR QB t o H _. cbn [run] in H. injection H as _ <-. exact I. Qed.

Lemma KQ_nil : forall f x (QN QR : cst -> Prop) QB, QN x -> KQ f [] x QN QR QB.
Proof.
  intros [|f] x QN QR QB HQ t o H _; cbn [run] in H; injection H as _ <-; [exact I | exact HQ].
Qed.

(* The lemmas below ask the rest of the list at EVERY fuel: the script never
   takes the fuel apart, and a state is handed on as the kernel computed it
   in a goal of its own (`pstep1 ... = Some y`), the list out of sight. *)

Lemma KQ_plain : forall f p i r x y QN QR QB,
  pstep1 uo bo i x = Some y ->
  (forall f', KQ f' r y QN QR QB) ->
  KQ f (NPlain p i :: r) x QN QR QB.
Proof.
  intros [|f] p i r x y QN QR QB E Hk; [apply KQ_zero |].
  intros t o H Ht. rewrite run_cons in H. cbn [node_run] in H. rewrite E in H.
  destruct (run uo bo O f r y) as [t2 o2] eqn:E2. injection H as <- <-.
  apply (Hk f t2 o2 E2). intros q z Hz. apply (Ht q z). right. exact Hz.
Qed.

Lemma KQ_ret : forall f p r x (QN QR : cst -> Prop) QB,
  QR x -> KQ f (NReturn p :: r) x QN QR QB.
Proof.
  intros [|f] p r x QN QR QB HQ; [apply KQ_zero |].
  intros t o H _. rewrite run_cons in H. cbn [node_run] in H.
  injection H as _ <-. exact HQ.
Qed.

(* An instruction a tame run does not come to. *)
Lemma KQ_wild : forall f n r x QN QR QB,
  In (npos n) W -> KQ f (n :: r) x QN QR QB.
Proof.
  intros [|f] n r x QN QR QB Hw; [apply KQ_zero |].
  intros t o H Ht. exfalso. exact (Ht _ _ (run_head f n r x t o H) Hw).
Qed.

(* `memory.size`: a value of its own on the stack, memory as it was. *)
Lemma KQ_other : forall f p np nr r l stk stk' m g e QN QR QB,
  results O nr e ++ skipn np stk = stk' ->
  (forall f', KQ f' r (mkC l stk' m g (S e)) QN QR QB) ->
  KQ f (NOther p np nr false :: r) (mkC l stk m g e) QN QR QB.
Proof.
  intros [|f] p np nr r l stk stk' m g e QN QR QB Es Hk; [apply KQ_zero |].
  intros t o H Ht. rewrite run_cons in H. cbn [node_run cloc cstk cmem cglo cev] in H.
  destruct (np <=? length stk)%nat.
  - rewrite Es in H. destruct (run uo bo O f r (mkC l stk' m g (S e))) as [t2 o2] eqn:E2.
    injection H as <- <-.
    apply (Hk f t2 o2 E2). intros q z Hz. apply (Ht q z). right. exact Hz.
  - injection H as _ <-. exact I.
Qed.

(* What follows an `if` that leaves no value, entered on the stack `st`. *)
Definition goes_on (st : list Z) (r : list node)
  (QN QR : cst -> Prop) (QB : nat -> cst -> Prop) (s' : cst) : Prop :=
  forall f, KQ f r (with_stk s' st) QN QR QB.

(* An `if` that leaves no value: each way, by the value tested. *)
Lemma KQ_if : forall f p he thn els r l c st m g e QN QR QB,
  ((u32 c =? 0) = false ->
   forall f', KQ f' thn (mkC l [] m g e) (goes_on st r QN QR QB) QR
                 (fun k s' => match k with 0%nat => goes_on st r QN QR QB s' | S k' => QB k' s' end)) ->
  ((u32 c =? 0) = true ->
   forall f', KQ f' els (mkC l [] m g e) (goes_on st r QN QR QB) QR
                 (fun k s' => match k with 0%nat => goes_on st r QN QR QB s' | S k' => QB k' s' end)) ->
  KQ f (NIf p false he thn els :: r) (mkC l (c :: st) m g e) QN QR QB.
Proof.
  intros [|f] p he thn els r l c st m g e QN QR QB Hthn Hels; [apply KQ_zero |].
  intros t o H Ht. rewrite run_cons in H. cbn [node_run cstk] in H.
  change (with_stk (mkC l (c :: st) m g e) []) with (mkC l [] m g e) in H.
  destruct (run uo bo O f (if u32 c =? 0 then els else thn) (mkC l [] m g e)) as [tb ob] eqn:Eb.
  assert (Htb : tame tb).
  { intros q y Hy. apply (Ht q y).
    destruct (leave false st ob) as [s1 | k s1 | s1 | |];
      try (injection H as <- _; right; exact Hy).
    destruct (run uo bo O f r s1) as [t2 o2]. injection H as <- _.
    right. apply in_or_app. left. exact Hy. }
  assert (Hh : holds (goes_on st r QN QR QB) QR
                     (fun k s' => match k with 0%nat => goes_on st r QN QR QB s' | S k' => QB k' s' end) ob).
  { destruct (u32 c =? 0) eqn:Ec.
    - exact (Hels eq_refl f tb ob Eb Htb).
    - exact (Hthn eq_refl f tb ob Eb Htb). }
  assert (Hgo : forall s', goes_on st r QN QR QB s' ->
            forall t0 o0,
              (let '(t2, o2) := run uo bo O f r (with_stk s' st) in (((p, mkC l (c :: st) m g e) :: tb) ++ t2, o2))
              = (t0, o0) -> tame t0 -> holds QN QR QB o0).
  { intros s' Hg t0 o0 H0 Ht0.
    destruct (run uo bo O f r (with_stk s' st)) as [t2 o2] eqn:E2.
    injection H0 as <- <-. apply (Hg f t2 o2 E2).
    intros q y Hy. apply (Ht0 q y). right. apply in_or_app. right. exact Hy. }
  destruct ob as [s' | [|k] s' | s' | |]; cbn [leave leave_at arity holds length Nat.leb firstn app] in *.
  - exact (Hgo s' Hh t o H Ht).
  - exact (Hgo s' Hh t o H Ht).
  - injection H as _ <-. exact Hh.
  - injection H as _ <-. exact Hh.
  - injection H as _ <-. exact I.
  - injection H as _ <-. exact I.
Qed.

(* The end of an `if`'s branch: on with what follows the `if`. *)
Lemma KQ_on : forall f l stk st m g e r QN QR QB QR' QB',
  (forall f', KQ f' r (mkC l st m g e) QN QR QB) ->
  KQ f [] (mkC l stk m g e) (goes_on st r QN QR QB) QR' QB'.
Proof.
  intros f l stk st m g e r QN QR QB QR' QB' Hk. apply KQ_nil. intro f'. exact (Hk f').
Qed.

(* A block whose first instruction a tame run does not come to. *)
Lemma KQ_block_wild : forall f p res n body r x QN QR QB,
  In (npos n) W -> KQ f (NBlock p res (n :: body) :: r) x QN QR QB.
Proof.
  intros [|f] p res n body r x QN QR QB Hw; [apply KQ_zero |].
  intros t o H Ht. rewrite run_cons in H. cbn [node_run] in H.
  destruct f as [|f'].
  - cbn [run leave] in H. injection H as _ <-. exact I.
  - exfalso.
    destruct (run uo bo O (S f') (n :: body) (with_stk x [])) as [tb ob] eqn:Eb.
    pose proof (run_head f' n body (with_stk x []) tb ob Eb) as Hin.
    apply (Ht (npos n) (with_stk x [])); [| exact Hw].
    destruct (leave res (cstk x) ob) as [s1 | k s1 | s1 | |];
      try (injection H as <- _; right; exact Hin).
    destruct (run uo bo O (S f') r s1) as [t2 o2]. injection H as <- _.
    right. apply in_or_app. left. exact Hin.
Qed.

End Steps.

(* ══ THE STATEMENT ═════════════════════════════════════════════════════ *)

(* The state a run ends in has the block returned on top of its stack, and
   every byte outside that block's header and the list heads is as `m0`
   has it. *)
Definition returned (m0 : Z -> Z) (s' : cst) : Prop :=
  exists r rest, cstk s' = r :: rest
    /\ forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> cmem s' z = m0 z.

Definition alloc_writes (tree : list node) : Prop :=
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    (forall q y, In (q, y) tr -> ~ In q (wild tree)) ->
    forall sf, outst o sf -> returned (cmem s) sf.

Lemma alloc_writes_intro : forall tree,
  (forall uo bo O fuel s,
     KQ uo bo O (wild tree) fuel tree s (returned (cmem s)) (returned (cmem s)) (fun _ _ => False)) ->
  alloc_writes tree.
Proof.
  intros tree H uo bo O fuel s tr o Hr Ht sf Hs.
  pose proof (H uo bo O fuel s tr o Hr Ht) as Hh.
  destruct o as [s1 | l s1 | s1 | |]; cbn [holds outst] in *; try contradiction; subst sf; exact Hh.
Qed.

Lemma class_below : forall bo cls,
  (u32 (bsem bo BLtU32 cls 13) =? 0) = false -> u32 cls < 13.
Proof.
  intros bo cls H. cbn [bsem] in H. change (u32 13) with 13 in H.
  destruct (u32 cls <? 13) eqn:E; [apply Z.ltb_lt in E; exact E |].
  vm_compute in H. discriminate H.
Qed.

(* ══ THE BODY StructuralDecode.v LISTS ═════════════════════════════════ *)

(* The body StructuralDecode.v lists (the out-of-memory message at address 0,
   the heap's global number 1, the exit calling functions 6 and 2, each
   taking one operand and leaving none). *)
Definition alloc_probe_tree : list node :=
  Eval vm_compute in
    match parse_body (fun _ => Some (1%nat, 0%nat)) (fun _ => None) StructuralDecode.alloc_bytes with
    | Some t => t
    | None => []
    end.

(* ══ THE PROOF SCRIPT ══════════════════════════════════════════════════ *)

Ltac kq_in := repeat (first [left; reflexivity | right]).

(* One instruction of the list; an `if` both ways; a branch's end on to what
   follows. Stops at a `return` and at the list's own end. *)
Ltac kq_step EW :=
  lazymatch goal with
  | |- KQ _ _ _ _ _ (NPlain _ _ :: _) _ _ _ _ =>
      eapply KQ_plain;
      [ cbn -[mload mstore bsem usem u32]; unfold with_stk; cbn [cloc cstk cmem cglo cev]; reflexivity
      | intros ? ]
  | |- KQ _ _ _ _ _ (NOther _ _ _ false :: _) _ _ _ _ =>
      eapply KQ_other; [cbn [results map seq app skipn]; reflexivity | intros ? ]
  | |- KQ _ _ _ _ _ (NCall _ _ _ _ :: _) _ _ _ _ =>
      apply KQ_wild; rewrite EW; vm_compute; kq_in
  | |- KQ _ _ _ _ _ (NOther _ _ _ true :: _) _ _ _ _ =>
      apply KQ_wild; rewrite EW; vm_compute; kq_in
  | |- KQ _ _ _ _ _ (NBlock _ _ (NLoop _ _ _ :: _) :: _) _ _ _ _ =>
      apply KQ_block_wild; rewrite EW; vm_compute; kq_in
  | |- KQ _ _ _ _ _ (NIf _ false _ _ _ :: _) _ _ _ _ =>
      let Ec := fresh "Ec" in apply KQ_if; intros Ec ?
  | |- KQ _ _ _ _ _ [] _ (goes_on _ _ _ _ _ _ _ _ _) _ _ =>
      apply KQ_on; intros ?
  end.

(* The state at the end: the value on top of the stack, and each store past
   the byte asked about. *)
Ltac kq_end :=
  eexists; eexists; split; [cbn [cstk]; reflexivity |];
  let z := fresh "z" in
  let Hz1 := fresh "Hz" in
  let Hz2 := fresh "Hz" in
  intros z Hz1 Hz2; cbn [cmem];
  repeat match goal with
         | Ec : (u32 (bsem ?bo BLtU32 ?cls 13) =? 0) = false |- _ =>
             let S1 := fresh "S" in
             pose proof (slot_range bo cls (class_below bo cls Ec)) as S1; clear Ec
         end;
  repeat (rewrite mstore_out; [| lia]);
  reflexivity.

(* `alloc_writes t` of a tree given by name: the tree is run an instruction
   at a time, both ways at each `if`. A branch ends at the first call, at a
   `memory.grow` or at a loop (a tame run comes to none), in a `return` or
   at the tree's end; at those last two the stores made are told apart from
   the byte asked about. Of the allocator's tree six ends are left: the pop
   of a class's list (a `return`), twice by whether the request was raised
   to 16; the bump, four times by that and by whether the request is a
   class's. *)
Ltac alloc_auto t :=
  apply alloc_writes_intro;
  let uo := fresh "uo" in
  let bo := fresh "bo" in
  let O := fresh "O" in
  let fuel := fresh "fuel" in
  let s := fresh "s" in
  intros uo bo O fuel s;
  let l0 := fresh "l" in
  let st0 := fresh "st" in
  let m0 := fresh "m" in
  let g0 := fresh "g" in
  let e0 := fresh "e" in
  destruct s as [l0 st0 m0 g0 e0]; cbn [cmem];
  let W := fresh "W" in
  let EW := fresh "EW" in
  remember (wild t) as W eqn:EW;
  unfold t;
  repeat (kq_step EW);
  first [apply KQ_ret | apply KQ_nil]; kq_end.

(* The body StructuralDecode.v lists. A module's own allocator differs from
   it (the address of its out-of-memory message, what its exit calls, the
   number of the heap's global, so the byte every later instruction starts
   at): the script is run on each module's tree. *)
Theorem alloc_probe_writes : alloc_writes alloc_probe_tree.
Proof. alloc_auto alloc_probe_tree. Qed.

Print Assumptions alloc_probe_writes.

(* A run the kernel computes: a request of 20 bytes, the class's list empty,
   the heap's frontier at 4096, one page of memory. It comes to no call, no
   `memory.grow` and no loop; it ends with 4096 on the stack, the header
   there (count 1, length 20, capacity 20) and nothing else changed. *)
Definition ex_alloc_state : cst :=
  mkC (fun x => if x =? 0 then 20 else 0) [] (fun _ => 0) (fun g => if g =? 1 then 4096 else 0) 0.

Definition ex_alloc_run : trace * outcome :=
  run ex_clz (fun _ _ _ => 0) (mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 1)) 600 alloc_probe_tree
      ex_alloc_state.

Example a_bump_allocation_is_tame :
  forallb (fun e => negb (existsb (Nat.eqb (fst e)) (wild alloc_probe_tree))) (fst ex_alloc_run) = true
  /\ match snd ex_alloc_run with
     | ONext s' => cstk s' = [4096]
                   /\ map (cmem s') [4096; 4100; 4104; 4108; 52] = [1; 20; 20; 0; 0]
     | _ => False
     end.
Proof. vm_compute. split; [reflexivity | split; reflexivity]. Qed.
