(* Almide trust spine — where the free routine writes, in every run of its tree.

   GuardParts.v takes what a call of the free routine changes as a PREMISE
   (it leaves the bytes asked about as it found them). This file says it of
   the routine's own tree in the reference run (GuardWasmRef.v's `run`), for
   the runs that do not take the large free list's path:

     `free_tree`    the tree GuardWasmRef.v's parser reads off the routine's
                    body as StructuralDecode.v lists its bytes (`free_bytes`:
                    the bytes the Rust-side pin holds the emitter to);
     `free_writes`  in every run of that tree, from any state, under any
                    meaning of the numeric instructions outside GuardPath.v's
                    table (`i32.clz` is one), that never comes to byte 40 of
                    the body -- the first instruction of the branch taken for
                    a block of more than the thirteen size classes -- every
                    byte is, in every state of the run and at its end, what
                    it was at the start, except
                      the four bytes at `block + 12` (the block's first
                      payload word, where the routine links it into its
                      class's list), `block` being what local 0 held on entry,
                      and the bytes 48..99 (the thirteen list heads).

     `free_small_block`
                    which runs those are, by the state they start in: when
                    `i32.clz` means the count of leading zeros and the
                    capacity word of the block (at `block + 8`) is at most
                    65520, no run comes to byte 40.

   So of such a run the premise is a theorem, for every byte that is not the
   freed block's first payload word and not below 100.

   What it does NOT say. Nothing of a run that takes the large list's path
   (it walks the list in memory and writes the nodes it finds: what those are
   is the allocator's invariant, not a fact about one run). Nothing ties the
   run to a call of the routine in another function's run -- GuardFreeSet.v
   does that, as GuardCompose.v does for a member of a set. That `block` is a
   block, that it was allocated, that it is freed once: not here. And the
   reference run is this spine's own account of an instruction, held against
   two engines by the differential test, not a theorem about the engines. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame.
From AlmideTrust Require StructuralDecode.
Import ListNotations.
Open Scope Z_scope.

(* The routine has no call and no typed block: the parser is asked nothing
   about signatures. *)
Definition free_tree : list node :=
  Eval vm_compute in
    match parse_body (fun _ => None) (fun _ => None) StructuralDecode.free_bytes with
    | Some t => t
    | None => []
    end.

Lemma free_tree_read :
  parse_body (fun _ => None) (fun _ => None) StructuralDecode.free_bytes = Some free_tree.
Proof. vm_compute. reflexivity. Qed.

(* The byte the large list's branch starts at. *)
Definition free_large : nat := 40%nat.

Lemma mstore_out : forall m w a v z, ~ (a <= z < a + w) -> mstore m w a v z = m z.
Proof.
  intros m w a v z H. unfold mstore.
  destruct ((a <=? z) && (z <? a + w)) eqn:E; [| reflexivity].
  apply andb_prop in E. destruct E as [E1 E2]. apply Z.leb_le in E1. apply Z.ltb_lt in E2.
  exfalso. apply H. lia.
Qed.

Section FreeRun.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* What local 0 held on entry, and the memory then. *)
Variable b : Z.
Variable m0 : Z -> Z.

Definition stays (z : Z) : Prop := ~ (b + 12 <= z < b + 16) /\ ~ (48 <= z < 100).

Definition kept (y : cst) : Prop := forall z, stays z -> cmem y z = m0 z.

Definition small (t : trace) : Prop := forall y, ~ In (free_large, y) t.

(* Run from `x`, the list `ns` keeps the bytes that stay -- if the run does
   not come to the large list's branch. *)
Definition K (f : nat) (ns : list node) (x : cst) : Prop :=
  forall t o, run uo bo O f ns x = (t, o) -> small t ->
  (forall q y, In (q, y) t -> kept y) /\ (forall s', outst o s' -> kept s').

Lemma K_zero : forall ns x, K 0 ns x.
Proof.
  intros ns x t o H _. cbn [run] in H. injection H as <- <-.
  split; [intros q y [] | intros s' []].
Qed.

Lemma K_nil : forall f x, kept x -> K f [] x.
Proof.
  intros [|f] x HA t o H _; cbn [run] in H; injection H as <- <-.
  - split; [intros q y [] | intros s' []].
  - split; [intros q y [] | intros s' E; cbn [outst] in E; subst s'; exact HA].
Qed.

Lemma K_plain : forall f p i r x,
  kept x ->
  (forall x', pstep1 uo bo i x = Some x' -> K f r x') ->
  K (S f) (NPlain p i :: r) x.
Proof.
  intros f p i r x HA Hk t o H Hs. cbn [run node_run] in H.
  destruct (pstep1 uo bo i x) as [x'|] eqn:E.
  - destruct (run uo bo O f r x') as [t2 o2] eqn:E2. injection H as <- <-.
    destruct (Hk x' eq_refl t2 o2 E2) as [H1 H2].
    { intros y Hy. apply (Hs y). right. exact Hy. }
    split; [| exact H2].
    intros q y [Hq | Hq]; [injection Hq as _ <-; exact HA | exact (H1 q y Hq)].
  - injection H as <- <-.
    split; [intros q y [Hq | []]; injection Hq as _ <-; exact HA | intros s' []].
Qed.

Lemma kept_stk : forall x st, kept x -> kept (with_stk x st).
Proof. intros x st H z Hz. cbn [with_stk cmem]. exact (H z Hz). Qed.

(* How a list headed by an `if` with no `else` runs, by its fuel and the
   value tested. *)
Lemma run_if_one : forall p res he thn els r x c st,
  cstk x = c :: st ->
  run uo bo O 1 (NIf p res he thn els :: r) x = ([(p, x)], OFuel).
Proof.
  intros p res he thn els r x c st Es. cbn [run node_run]. rewrite Es. cbn [leave]. reflexivity.
Qed.

Lemma run_if_step : forall f p res he thn els r x,
  run uo bo O (S f) (NIf p res he thn els :: r) x
  = (let '(t1, o1) := node_run uo bo O (run uo bo O f) (NIf p res he thn els) x in
     match o1 with
     | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
     | _ => (t1, o1)
     end).
Proof. reflexivity. Qed.

Lemma run_if_skip : forall f p thn r x c st,
  cstk x = c :: st ->
  (u32 c =? 0) = true ->
  run uo bo O (S (S f)) (NIf p false false thn [] :: r) x
  = (let '(t2, o2) := run uo bo O (S f) r (with_stk (with_stk x []) st) in ((p, x) :: t2, o2)).
Proof.
  intros f p thn r x c st Es Ec. rewrite run_if_step. cbn [node_run]. rewrite Es, Ec.
  change (run uo bo O (S f) [] (with_stk x [])) with (([] : trace), ONext (with_stk x [])).
  cbn [leave leave_at arity].
  change (cstk (with_stk x [])) with (@nil Z).
  cbn [length Nat.leb firstn app]. reflexivity.
Qed.

Lemma run_if_ret : forall f p q r x c st,
  cstk x = c :: st ->
  (u32 c =? 0) = false ->
  run uo bo O (S (S f)) (NIf p false false [NReturn q] [] :: r) x
  = ([(p, x); (q, with_stk x [])], ORet (with_stk x [])).
Proof.
  intros f p q r x c st Es Ec. rewrite run_if_step. cbn [node_run]. rewrite Es, Ec.
  change (run uo bo O (S f) [NReturn q] (with_stk x []))
    with ([(q, with_stk x [])], ORet (with_stk x [])).
  cbn [leave]. reflexivity.
Qed.

(* A run that takes the branch comes to the branch's first instruction. *)
Lemma run_if_enter : forall f p q i rest r x c st t o,
  cstk x = c :: st ->
  (u32 c =? 0) = false ->
  run uo bo O (S (S f)) (NIf p false false (NPlain q i :: rest) [] :: r) x = (t, o) ->
  In (q, with_stk x []) t.
Proof.
  intros f p q i rest r x c st t o Es Ec H. rewrite run_if_step in H. cbn [node_run] in H.
  rewrite Es, Ec in H.
  destruct (run uo bo O (S f) (NPlain q i :: rest) (with_stk x [])) as [tb ob] eqn:Eb.
  assert (Hin : In (q, with_stk x []) tb).
  { cbn [run node_run] in Eb.
    destruct (pstep1 uo bo i (with_stk x [])) as [x'|].
    - destruct (run uo bo O f rest x') as [t2 o2]. injection Eb as <- _. left. reflexivity.
    - injection Eb as <- _. left. reflexivity. }
  destruct (leave false st ob) as [s1 | l s1 | s1 | |].
  - destruct (run uo bo O (S f) r s1) as [t2 o2]. injection H as <- _.
    right. apply in_or_app. left. exact Hin.
  - injection H as <- _. right. exact Hin.
  - injection H as <- _. right. exact Hin.
  - injection H as <- _. right. exact Hin.
  - injection H as <- _. right. exact Hin.
Qed.

Lemma K_skip : forall f p thn r x c st,
  cstk x = c :: st ->
  (u32 c =? 0) = true ->
  kept x ->
  K (S f) r (with_stk (with_stk x []) st) ->
  K (S (S f)) (NIf p false false thn [] :: r) x.
Proof.
  intros f p thn r x c st Es Ec HA Hk t o H Hs.
  rewrite (run_if_skip f p thn r x c st Es Ec) in H.
  destruct (run uo bo O (S f) r (with_stk (with_stk x []) st)) as [t2 o2] eqn:E2.
  injection H as <- <-.
  destruct (Hk t2 o2 E2) as [H1 H2].
  { intros y Hy. apply (Hs y). right. exact Hy. }
  split; [| exact H2].
  intros q0 y [Hq | Hq]; [injection Hq as _ <-; exact HA | exact (H1 q0 y Hq)].
Qed.

Lemma K_one : forall p res he thn els r x c st,
  cstk x = c :: st -> kept x -> K 1 (NIf p res he thn els :: r) x.
Proof.
  intros p res he thn els r x c st Es HA t o H _.
  rewrite (run_if_one p res he thn els r x c st Es) in H. injection H as <- <-.
  split; [intros q0 y [Hq | []]; injection Hq as _ <-; exact HA | intros s' []].
Qed.

(* An `if` with no `else` whose branch is one `return`. *)
Lemma K_if_ret : forall f p q r x c st,
  cstk x = c :: st ->
  kept x ->
  ((u32 c =? 0) = true -> K f r (with_stk (with_stk x []) st)) ->
  K (S f) (NIf p false false [NReturn q] [] :: r) x.
Proof.
  intros f p q r x c st Es HA Hk.
  destruct f as [|f']; [exact (K_one p false false _ _ r x c st Es HA) |].
  destruct (u32 c =? 0) eqn:Ec.
  - exact (K_skip f' p _ r x c st Es Ec HA (Hk eq_refl)).
  - intros t o H _. rewrite (run_if_ret f' p q r x c st Es Ec) in H. injection H as <- <-.
    split.
    + intros q0 y [Hq | [Hq | []]]; injection Hq as _ <-; [exact HA | exact (kept_stk x [] HA)].
    + intros s' E. cbn [outst] in E. subst s'. exact (kept_stk x [] HA).
Qed.

(* An `if` with no `else` whose branch starts at the large list's byte: a
   run that takes it comes to that byte. *)
Lemma K_if_large : forall f p i rest r x c st,
  cstk x = c :: st ->
  kept x ->
  ((u32 c =? 0) = true -> K f r (with_stk (with_stk x []) st)) ->
  K (S f) (NIf p false false (NPlain free_large i :: rest) [] :: r) x.
Proof.
  intros f p i rest r x c st Es HA Hk.
  destruct f as [|f']; [exact (K_one p false false _ _ r x c st Es HA) |].
  destruct (u32 c =? 0) eqn:Ec.
  - exact (K_skip f' p _ r x c st Es Ec HA (Hk eq_refl)).
  - intros t o H Hs. exfalso.
    exact (Hs _ (run_if_enter f' p free_large i rest r x c st t o Es Ec H)).
Qed.

(* The list head a class below thirteen has: 48 + 4 * class. *)
Lemma slot_range : forall cls,
  u32 cls < 13 ->
  48 <= u32 (bsem bo BAdd32 (bsem bo BShl32 cls 2) 48)
  /\ u32 (bsem bo BAdd32 (bsem bo BShl32 cls 2) 48) + 4 <= 100.
Proof.
  intros cls H. cbn [bsem]. unfold u32 in *. unfold M32 in *.
  pose proof (Z.mod_pos_bound cls 4294967296 ltac:(lia)) as Hk.
  set (k := cls mod 4294967296) in *.
  change (2 mod 4294967296 mod 32) with 2. change (2 ^ 2) with 4.
  change (48 mod 4294967296) with 48.
  rewrite (Z.mod_small (k * 4)) by lia.
  rewrite (Z.mod_small (k * 4)) by lia.
  rewrite (Z.mod_small (k * 4 + 48)) by lia.
  rewrite (Z.mod_small (k * 4 + 48)) by lia.
  lia.
Qed.

Lemma class_small : forall cls,
  (u32 (bsem bo BGeU32 cls 13) =? 0) = true -> u32 cls < 13.
Proof.
  intros cls H. cbn [bsem] in H. change (u32 13) with 13 in H.
  destruct (u32 cls <? 13) eqn:E; [apply Z.ltb_lt in E; exact E |].
  vm_compute in H. discriminate H.
Qed.

(* (`injection` would unfold the operators in the state it hands back.) *)
Lemma some_eq : forall (A : Type) (a a' : A), Some a = Some a' -> a = a'.
Proof. intros A a a' H. congruence. Qed.

(* One plain instruction of the list: the state it is come to in keeps the
   bytes, and the state it leaves is the next one to ask. *)
Ltac kstep tac :=
  match goal with
  | |- K ?f (NPlain _ _ :: _) _ =>
      let f' := fresh "f" in
      destruct f as [|f']; [apply K_zero |];
      apply K_plain;
      [ tac
      | let x' := fresh "x" in
        let E := fresh "E" in
        intros x' E; cbn -[mload mstore bsem usem u32] in E;
        unfold with_stk in E; cbn [cloc cstk cmem cglo cev] in E;
        apply some_eq in E; subst x' ]
  end.

Ltac kfuel :=
  match goal with
  | |- K ?f _ _ => let f' := fresh "f" in destruct f as [|f']; [apply K_zero |]
  end.

Lemma free_K : forall fuel s,
  u32 (cloc s 0) = b -> cmem s = m0 -> K fuel free_tree s.
Proof.
  intros fuel s Hb Hm. unfold free_tree.
  (* up to the test of the total against 16: nothing is written *)
  do 10 (kstep ltac:(intros z _; cbn [cmem]; rewrite Hm; reflexivity)).
  kfuel.
  eapply K_if_ret;
    [ cbn [cstk]; reflexivity
    | intros z _; cbn [cmem]; rewrite Hm; reflexivity
    | intros _; unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  (* the class, and its test against 13 *)
  do 10 (kstep ltac:(intros z _; cbn [cmem]; rewrite Hm; reflexivity)).
  kfuel.
  eapply K_if_large;
    [ cbn [cstk]; reflexivity
    | intros z _; cbn [cmem]; rewrite Hm; reflexivity
    | intros Hc; unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  apply class_small in Hc.
  (* the list head's address, and the first store: the block's first payload word *)
  do 10 (kstep ltac:(intros z _; cbn [cmem]; rewrite Hm; reflexivity)).
  (* the second store: the list head *)
  do 3 (kstep ltac:(intros z Hz; cbn [cmem]; rewrite mstore_out;
                    [rewrite Hm; reflexivity | rewrite Hb; intro Hin; apply (proj1 Hz); lia])).
  apply K_nil. intros z Hz. cbn [cmem].
  destruct (slot_range _ Hc) as [S1 S2].
  rewrite mstore_out; [| intro Hin; apply (proj2 Hz); lia].
  rewrite mstore_out; [rewrite Hm; reflexivity | rewrite Hb; intro Hin; apply (proj1 Hz); lia].
Qed.

End FreeRun.

(* ══ THE STATEMENT ═════════════════════════════════════════════════════ *)

Theorem free_writes : forall uo bo O fuel s tr o,
  run uo bo O fuel free_tree s = (tr, o) ->
  (forall y, ~ In (free_large, y) tr) ->
  forall z,
    ~ (u32 (cloc s 0) + 12 <= z < u32 (cloc s 0) + 16) ->
    ~ (48 <= z < 100) ->
    (forall q y, In (q, y) tr -> cmem y z = cmem s z)
    /\ (forall s', outst o s' -> cmem s' z = cmem s z).
Proof.
  intros uo bo O fuel s tr o Hr Hs z Hz1 Hz2.
  destruct (free_K uo bo O (u32 (cloc s 0)) (cmem s) fuel s eq_refl eq_refl tr o Hr Hs) as [H1 H2].
  split.
  - intros q y Hy. exact (H1 q y Hy z (conj Hz1 Hz2)).
  - intros s' Hs'. exact (H2 s' Hs' z (conj Hz1 Hz2)).
Qed.

Print Assumptions free_writes.

(* The same of the bytes a predicate holds, as GuardCompose.v asks it of a
   call: bytes at or above a heap start no lower than 100, none of them the
   freed block's first payload word. *)
Corollary free_keeps : forall uo bo O fuel s tr o (P : Z -> Prop) H0,
  run uo bo O fuel free_tree s = (tr, o) ->
  (forall y, ~ In (free_large, y) tr) ->
  100 <= H0 ->
  (forall z, P z -> H0 <= z) ->
  (forall z, P z -> ~ (u32 (cloc s 0) + 12 <= z < u32 (cloc s 0) + 16)) ->
  (forall q y, In (q, y) tr -> forall z, P z -> cmem y z = cmem s z)
  /\ (forall s', outst o s' -> forall z, P z -> cmem s' z = cmem s z).
Proof.
  intros uo bo O fuel s tr o P H0 Hr Hs Hh Hlow Hfirst.
  split.
  - intros q y Hy z Hz.
    refine (proj1 (free_writes uo bo O fuel s tr o Hr Hs z (Hfirst z Hz) _) q y Hy).
    intro Hc. specialize (Hlow z Hz). lia.
  - intros s' Hs' z Hz.
    refine (proj2 (free_writes uo bo O fuel s tr o Hr Hs z (Hfirst z Hz) _) s' Hs').
    intro Hc. specialize (Hlow z Hz). lia.
Qed.

(* ══ WHICH RUNS STAY OFF THE LARGE LIST, BY THE BLOCK'S CAPACITY ═══════ *)

(* `free_writes` asks of the RUN that it not come to the large list's
   branch. Said of the state it starts in: when `i32.clz` means the count of
   leading zeros and the block's capacity word (at `block + 8`) is at most
   65520, no run comes there. *)
Definition clz_means (uo : Z -> Z -> Z) : Prop :=
  forall v, 0 < v < M32 -> uo 103 v = 31 - Z.log2 v.

Lemma small_class : forall uo bo cap,
  clz_means uo ->
  0 <= cap <= 65520 ->
  (u32 (bsem bo BLtU32 (bsem bo BAnd32 (bsem bo BAdd32 cap 15) 4294967292) 16) =? 0) = true ->
  (u32 (bsem bo BGeU32
          (bsem bo BSub32 28
             (usem uo (UOther 103)
                (bsem bo BSub32 (bsem bo BAnd32 (bsem bo BAdd32 cap 15) 4294967292) 1)))
          13) =? 0) = true.
Proof.
  intros uo bo cap Hclz Hcap H16. cbn [bsem usem] in *.
  assert (Ha : u32 ((u32 cap + u32 15) mod M32) = cap + 15).
  { unfold u32, M32. rewrite (Z.mod_small cap) by lia. change (15 mod 4294967296) with 15.
    rewrite (Z.mod_small (cap + 15)) by lia. rewrite (Z.mod_small (cap + 15)) by lia. reflexivity. }
  rewrite Ha in *. change (u32 4294967292) with 4294967292 in *.
  set (T := Z.land (cap + 15) 4294967292) in *.
  assert (HT0 : 0 <= T). { subst T. apply Z.land_nonneg. left. lia. }
  assert (HTlog : Z.log2 T <= 15).
  { pose proof (Z.log2_land (cap + 15) 4294967292 ltac:(lia) ltac:(lia)) as Hl. fold T in Hl.
    assert (Hm : Z.log2 (cap + 15) <= Z.log2 65535) by (apply Z.log2_le_mono; lia).
    replace (Z.log2 65535) with 15 in Hm by reflexivity. lia. }
  assert (HT16 : 16 <= u32 T).
  { destruct (u32 T <? u32 16) eqn:E; [vm_compute in H16; discriminate H16 |].
    apply Z.ltb_ge in E. change (u32 16) with 16 in E. exact E. }
  assert (HTpos : 0 < T).
  { destruct (Z.eq_dec T 0) as [E0 | E0]; [| lia].
    rewrite E0 in HT16. change (u32 0) with 0 in HT16. lia. }
  assert (HTlt : T < 65536). { change 65536 with (2 ^ 16). apply Z.log2_lt_pow2; lia. }
  assert (HuT : u32 T = T). { unfold u32, M32. apply Z.mod_small. lia. }
  rewrite HuT in *. change (u32 1) with 1. change (u32 28) with 28. change (u32 13) with 13.
  rewrite (Z.mod_small (T - 1)) by (unfold M32; lia).
  rewrite (Hclz (T - 1)) by (unfold M32; lia).
  assert (HL : 3 <= Z.log2 (T - 1) <= 15).
  { split.
    - replace 3 with (Z.log2 15) by reflexivity. apply Z.log2_le_mono. lia.
    - pose proof (Z.log2_le_mono (T - 1) T ltac:(lia)). lia. }
  set (L := Z.log2 (T - 1)) in *.
  replace (u32 (31 - L)) with (31 - L) by (unfold u32, M32; rewrite Z.mod_small; lia).
  replace ((28 - (31 - L)) mod M32) with (L - 3) by (unfold M32; rewrite Z.mod_small; lia).
  replace (u32 (L - 3)) with (L - 3) by (unfold u32, M32; rewrite Z.mod_small; lia).
  replace (L - 3 <? 13) with true by (symmetry; apply Z.ltb_lt; lia).
  reflexivity.
Qed.

Section FreeNever.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* Run from `x`, the list `ns` does not come to the large list's branch. *)
Definition NV (f : nat) (ns : list node) (x : cst) : Prop :=
  forall t o, run uo bo O f ns x = (t, o) -> forall y, ~ In (free_large, y) t.

Lemma NV_zero : forall ns x, NV 0 ns x.
Proof. intros ns x t o H y. cbn [run] in H. injection H as <- _. intros []. Qed.

Lemma NV_nil : forall f x, NV f [] x.
Proof. intros [|f] x t o H y; cbn [run] in H; injection H as <- _; intros []. Qed.

Lemma NV_plain : forall f p i r x,
  Nat.eqb p free_large = false ->
  (forall x', pstep1 uo bo i x = Some x' -> NV f r x') ->
  NV (S f) (NPlain p i :: r) x.
Proof.
  intros f p i r x Hp Hk t o H y Hin. cbn [run node_run] in H.
  destruct (pstep1 uo bo i x) as [x'|] eqn:E.
  - destruct (run uo bo O f r x') as [t2 o2] eqn:E2. injection H as <- _.
    destruct Hin as [Hq | Hq].
    + injection Hq as Hq _. rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
    + exact (Hk x' eq_refl t2 o2 E2 y Hq).
  - injection H as <- _. destruct Hin as [Hq | []].
    injection Hq as Hq _. rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
Qed.

Lemma NV_if_not : forall f p thn r x c st,
  cstk x = c :: st ->
  (u32 c =? 0) = true ->
  Nat.eqb p free_large = false ->
  NV f r (with_stk (with_stk x []) st) ->
  NV (S f) (NIf p false false thn [] :: r) x.
Proof.
  intros f p thn r x c st Es Ec Hp Hk t o H y Hin.
  destruct f as [|f'].
  - rewrite (run_if_one uo bo O p false false thn [] r x c st Es) in H. injection H as <- _.
    destruct Hin as [Hq | []]. injection Hq as Hq _. rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
  - rewrite (run_if_skip uo bo O f' p thn r x c st Es Ec) in H.
    destruct (run uo bo O (S f') r (with_stk (with_stk x []) st)) as [t2 o2] eqn:E2. injection H as <- _.
    destruct Hin as [Hq | Hq].
    + injection Hq as Hq _. rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
    + exact (Hk t2 o2 E2 y Hq).
Qed.

Lemma NV_if_ret : forall f p q r x c st,
  cstk x = c :: st ->
  Nat.eqb p free_large = false ->
  Nat.eqb q free_large = false ->
  ((u32 c =? 0) = true -> NV f r (with_stk (with_stk x []) st)) ->
  NV (S f) (NIf p false false [NReturn q] [] :: r) x.
Proof.
  intros f p q r x c st Es Hp Hq0 Hk.
  destruct (u32 c =? 0) eqn:Ec; [exact (NV_if_not f p _ r x c st Es Ec Hp (Hk eq_refl)) |].
  intros t o H y Hin. destruct f as [|f'].
  - rewrite (run_if_one uo bo O p false false [NReturn q] [] r x c st Es) in H. injection H as <- _.
    destruct Hin as [Hq | []]. injection Hq as Hq _. rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
  - rewrite (run_if_ret uo bo O f' p q r x c st Es Ec) in H. injection H as <- _.
    destruct Hin as [Hq | [Hq | []]]; injection Hq as Hq _.
    + rewrite Hq, Nat.eqb_refl in Hp. discriminate Hp.
    + rewrite Hq, Nat.eqb_refl in Hq0. discriminate Hq0.
Qed.

End FreeNever.

Ltac nstep :=
  match goal with
  | |- NV _ _ _ ?f (NPlain _ _ :: _) _ =>
      let f' := fresh "f" in
      destruct f as [|f']; [apply NV_zero |];
      apply NV_plain;
      [ reflexivity
      | let x' := fresh "x" in
        let E := fresh "E" in
        intros x' E; cbn -[mload mstore bsem usem u32] in E;
        unfold with_stk in E; cbn [cloc cstk cmem cglo cev] in E;
        apply some_eq in E; subst x' ]
  end.

Ltac nfuel :=
  match goal with
  | |- NV _ _ _ ?f _ _ => let f' := fresh "f" in destruct f as [|f']; [apply NV_zero |]
  end.

Theorem free_small_block : forall uo bo O fuel s tr o,
  clz_means uo ->
  mload (cmem s) 40 (u32 (cloc s 0) + 8) <= 65520 ->
  run uo bo O fuel free_tree s = (tr, o) ->
  forall y, ~ In (free_large, y) tr.
Proof.
  intros uo bo O fuel s tr o Hclz Hcap. revert tr o.
  change (NV uo bo O fuel free_tree s). unfold free_tree.
  pose proof (mload32_range (cmem s) (u32 (cloc s 0) + 8)) as Hr.
  do 10 nstep.
  nfuel.
  eapply NV_if_ret;
    [ cbn [cstk]; reflexivity | reflexivity | reflexivity
    | intros Hc1; unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  do 10 nstep.
  nfuel.
  eapply NV_if_not;
    [ cbn [cstk]; reflexivity
    | exact (small_class uo bo _ Hclz (conj (proj1 Hr) Hcap) Hc1)
    | reflexivity
    | unfold with_stk; cbn [cloc cstk cmem cglo cev] ].
  do 13 nstep.
  apply NV_nil.
Qed.

Print Assumptions free_small_block.

(* `free_writes` with its premise about the run replaced by one about the
   state the run starts in. *)
Corollary free_writes_by_capacity : forall uo bo O fuel s tr o,
  clz_means uo ->
  mload (cmem s) 40 (u32 (cloc s 0) + 8) <= 65520 ->
  run uo bo O fuel free_tree s = (tr, o) ->
  forall z,
    ~ (u32 (cloc s 0) + 12 <= z < u32 (cloc s 0) + 16) ->
    ~ (48 <= z < 100) ->
    (forall q y, In (q, y) tr -> cmem y z = cmem s z)
    /\ (forall s', outst o s' -> cmem s' z = cmem s z).
Proof.
  intros uo bo O fuel s tr o Hclz Hcap Hr z Hz1 Hz2.
  exact (free_writes uo bo O fuel s tr o Hr (free_small_block uo bo O fuel s tr o Hclz Hcap Hr) z Hz1 Hz2).
Qed.

(* Two runs the kernel computes, from a state whose block's capacity word
   says 20 (a total of 32: class 1, the list head at 52) and one whose says
   70000 (above the classes): the first never comes to the large list's
   branch, the second does. `clz` is given its meaning here. *)
Definition ex_clz (op v : Z) : Z :=
  if op =? 103 then 31 - Z.log2 (v mod 4294967296) else 0.

Definition ex_state (cap : Z) : cst :=
  mkC (fun x => if x =? 0 then 1000 else 0) []
      (fun a => if a =? 1008 then cap mod 256
                else if a =? 1009 then (cap / 256) mod 256
                else if a =? 1010 then (cap / 65536) mod 256 else 0)
      (fun _ => 0) 0.

Definition ex_run (cap : Z) : trace * outcome :=
  run ex_clz (fun _ _ _ => 0) (mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)) 400 free_tree (ex_state cap).

Example a_small_block_stays_off_the_large_list :
  existsb (fun e => Nat.eqb (fst e) free_large) (fst (ex_run 20)) = false
  /\ match snd (ex_run 20) with
     | ONext s' => map (cmem s') [1012; 1013; 52; 53; 2000] = [0; 0; 232; 3; 0]
     | _ => False
     end.
Proof. vm_compute. split; reflexivity. Qed.

Example a_large_block_takes_the_large_list :
  existsb (fun e => Nat.eqb (fst e) free_large) (fst (ex_run 70000)) = true.
Proof. vm_compute. reflexivity. Qed.
