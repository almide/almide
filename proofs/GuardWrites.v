(* Almide trust spine — what a whole function's run leaves alone.

   Every statement so far is about ONE access: when a run of the function
   comes to it, the bytes it touches are where the statement says. This file
   puts the statements about a function's WRITES together into one about the
   function:

     `kept`         a run of a tree, however it ends: bytes that none of its
                    instructions writes when the run comes to them, and that
                    the calls it makes leave as they were, are in every
                    state of the run what they were at its start. By
                    induction on the run of GuardWasmRef.v (blocks, loops
                    that turn again and again, branches, calls).

     `writes_kept`  a function whose EVERY writing instruction (a store,
                    `memory.copy`, `memory.fill`: read off its tree by the
                    kernel, `covered`) has a statement that its bytes lie in
                    a block the run's own calls of the allocator returned,
                    or below the heap (`judged`): in every run, the function
                    changes no byte outside those blocks and at or above the
                    heap's start but through the calls it makes.

     `length_words_kept`
                    so the blocks that were live when it was called, when
                    the allocator hands out none of their bytes again and
                    the calls leave them alone, hold in every state of the
                    run the bytes they held: their length words among them.

   `judged` is made of the theorems about one access, each with the
   computations it asks:

     `judged_path`   GuardPathAdequate.v's `adequate_same`, for a statement
                     against a block the path allocated;
     `judged_hcert`  GuardRulesAdequate.v's `header_adequate`, for a header
                     word of a block the path allocated;
     `judged_scert`  GuardRulesAdequate.v's `static_adequate`, for a store
                     at a constant address below the heap.

     `writes_kept_held`
                    the same for a function that, besides, writes the twelve
                    bytes at an address a local holds (a count, a length, a
                    capacity: the header rule's statement for a local,
                    `judged_held`): it changes no byte outside those three
                    places. That the local holds a block is not said here.

   What is NOT here: a function that writes the PAYLOAD of a block it was
   handed (a statement against a length word) is not in either class;
   nothing is said of what the function writes INTO the blocks it allocated
   or the headers it may write (that a length word is its block's size); and
   what the calls do is the reader's to say (`omem O k`), one function at a
   time. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHAT ONE INSTRUCTION WRITES ════════════════════════════════════════ *)

(* The bytes an instruction that is not control writes, come to with `stk`
   on the stack: `n` bytes from `lo`. *)
Definition wrange (i : plain) (stk : list Z) : option (Z * Z) :=
  match i with
  | QStore op off =>
      match stk with
      | _ :: a :: _ => Some (u32 a + off, match width op with Some w => w | None => 0 end)
      | _ => None
      end
  | QCopy => match stk with n :: _ :: d :: _ => Some (u32 d, u32 n) | _ => None end
  | QFill => match stk with n :: _ :: d :: _ => Some (u32 d, u32 n) | _ => None end
  | _ => None
  end.

Definition writer (i : plain) : bool :=
  match i with
  | QStore _ _ => true
  | QCopy => true
  | QFill => true
  | _ => false
  end.

Lemma wrange_writer : forall i stk r, wrange i stk = Some r -> writer i = true.
Proof. intros i stk r H. destruct i; cbn [wrange] in H; try discriminate H; reflexivity. Qed.

(* A byte outside what the instruction writes is what it was. *)
Lemma pstep1_mem : forall uo bo i s s',
  pstep1 uo bo i s = Some s' ->
  forall x, (forall lo n, wrange i (cstk s) = Some (lo, n) -> ~ (lo <= x < lo + n)) ->
  cmem s' x = cmem s x.
Proof.
  intros uo bo i s s' E x Hx.
  destruct i as [ | l | l | l | g | g | z | z | op | op | op off | op off | | | | ]; cbn [pstep1] in E.
  all: try (injection E as <-; reflexivity).
  all: destruct (cstk s) as [|v1 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v2 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; reflexivity).
  - (* a store *)
    injection E as <-. cbn [cmem]. unfold mstore.
    pose proof (Hx _ _ eq_refl) as Hx'.
    match goal with |- (if ?b then _ else _) = _ => destruct b eqn:Eb end; [| reflexivity].
    apply andb_prop in Eb. destruct Eb as [E1 E2]. apply Z.leb_le in E1. apply Z.ltb_lt in E2.
    exfalso. apply Hx'. split; assumption.
  - (* `select` *)
    destruct st as [|v3 st]; [discriminate E |]. injection E as <-. reflexivity.
  - (* `memory.copy` *)
    destruct st as [|v3 st]; [discriminate E |]. injection E as <-. cbn [cmem]. unfold mcopy.
    pose proof (Hx _ _ eq_refl) as Hx'.
    match goal with |- (if ?b then _ else _) = _ => destruct b eqn:Eb end; [| reflexivity].
    apply andb_prop in Eb. destruct Eb as [E1 E2]. apply Z.leb_le in E1. apply Z.ltb_lt in E2.
    exfalso. apply Hx'. split; assumption.
  - (* `memory.fill` *)
    destruct st as [|v3 st]; [discriminate E |]. injection E as <-. cbn [cmem]. unfold mfill.
    pose proof (Hx _ _ eq_refl) as Hx'.
    match goal with |- (if ?b then _ else _) = _ => destruct b eqn:Eb end; [| reflexivity].
    apply andb_prop in Eb. destruct Eb as [E1 E2]. apply Z.leb_le in E1. apply Z.ltb_lt in E2.
    exfalso. apply Hx'. split; assumption.
Qed.

(* ══ THE INSTRUCTIONS OF A TREE THAT ARE NOT CONTROL ═══════════════════ *)

Fixpoint plains1 (n : node) : list (nat * plain) :=
  match n with
  | NPlain p i => [(p, i)]
  | NBlock _ _ body => flat_map plains1 body
  | NLoop _ _ body => flat_map plains1 body
  | NIf _ _ _ thn els => flat_map plains1 thn ++ flat_map plains1 els
  | _ => []
  end.

Definition plains (ns : list node) : list (nat * plain) := flat_map plains1 ns.

Lemma plains_first : forall n r e, In e (plains1 n) -> In e (plains (n :: r)).
Proof. intros n r e H. unfold plains. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma plains_rest : forall n r e, In e (plains r) -> In e (plains (n :: r)).
Proof. intros n r e H. unfold plains in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma plains_one : forall n e, In e (plains [n]) -> In e (plains1 n).
Proof. intros n e H. unfold plains in H. cbn [flat_map] in H. rewrite app_nil_r in H. exact H. Qed.

(* ══ WHAT A RUN LEAVES ALONE ═══════════════════════════════════════════ *)

Section Kept.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The bytes asked about, and what they held. *)
Variable P : Z -> Prop.
Variable m0 : Z -> Z.

(* Whatever a call leaves (or `memory.grow`), it leaves those bytes so. *)
Hypothesis Hcalls : forall k x, P x -> omem O k x = m0 x.

Definition agrees (y : cst) : Prop := forall x, P x -> cmem y x = m0 x.

(* The instruction, come to in `y`, writes none of them. *)
Definition misses (i : plain) (y : cst) : Prop :=
  forall lo n, wrange i (cstk y) = Some (lo, n) -> forall x, P x -> ~ (lo <= x < lo + n).

Lemma agrees_mem : forall s s', cmem s' = cmem s -> agrees s -> agrees s'.
Proof. intros s s' E H x Hx. rewrite E. exact (H x Hx). Qed.

Definition list_kept (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  agrees s ->
  (forall q i y, In (q, i) (plains ns) -> In (q, y) t -> misses i y) ->
  (forall q y, In (q, y) t -> agrees y) /\ (forall s', outst o s' -> agrees s').

Definition node_kept (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) ->
  agrees s ->
  (forall q i y, In (q, i) (plains1 n) -> In (q, y) t -> misses i y) ->
  (forall q y, In (q, y) t -> agrees y) /\ (forall s', outst o s' -> agrees s').

Lemma node_kept_step : forall f, list_kept f -> node_kept f.
Proof.
  intros f IH n s t o E Hs Hm.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
      subst s1. intros x Hx. rewrite <- (Hs x Hx).
      apply (pstep1_mem uo bo i s s' Ei x).
      intros lo n Ew. exact (Hm pos i s (or_introl eq_refl) (or_introl eq_refl) lo n Ew x Hx).
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) tb ob Eb Hs
                (fun q i y Hi Hy => Hm q i y Hi (or_intror Hy))) as [He Ho].
    split.
    + intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
    + intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & _).
      exact (agrees_mem sb s' Em (Ho sb Hsb)).
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    assert (Hleave : forall t' o', ((pos, s) :: tb, leave res (cstk s) ob) = (t', o') ->
              (forall q i y, In (q, i) (plains1 (NLoop pos res body)) -> In (q, y) t' -> misses i y) ->
              (forall q y, In (q, y) t' -> agrees y) /\ (forall s', outst o' s' -> agrees s')).
    { intros t' o' E' Hm'. injection E' as <- <-.
      destruct (IH body (with_stk s []) tb ob Eb Hs
                  (fun q i y Hi Hy => Hm' q i y Hi (or_intror Hy))) as [He Ho].
      split.
      - intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      - intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & _).
        exact (agrees_mem sb s' Em (Ho sb Hsb)). }
    destruct ob as [sb | [|l] sb | sb | |]; try exact (Hleave t o E Hm).
    (* a branch to the loop: its body once more *)
    clear Hleave.
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E as <- <-.
    destruct (IH body (with_stk s []) tb (OBr 0 sb) Eb Hs
                (fun q i y Hi Hy => Hm q i y Hi (or_intror (in_or_app _ _ _ (or_introl Hy))))) as [He Ho].
    destruct (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' Er (Ho sb eq_refl)
                (fun q i y Hi Hy => Hm q i y (plains_one _ _ Hi)
                                      (or_intror (in_or_app _ _ _ (or_intror Hy))))) as [He' Ho'].
    split; [| exact Ho'].
    intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs |].
    apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He q y Hy) | exact (He' q y Hy)].
  - (* an `if` *)
    destruct (cstk s) as [|c st].
    + injection E as <- <-. split.
      * intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
      * intros s' Ho. cbn [outst] in Ho. contradiction.
    + destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
      injection E as <- <-.
      assert (Hsub : forall e, In e (plains (if u32 c =? 0 then els else thn)) ->
                               In e (plains1 (NIf pos res he thn els))).
      { intros e Hi. change (In e (plains thn ++ plains els)). apply in_or_app.
        destruct (u32 c =? 0); [right | left]; exact Hi. }
      destruct (IH _ (with_stk s []) tb ob Eb Hs
                  (fun q i y Hi Hy => Hm q i y (Hsub _ Hi) (or_intror Hy))) as [He Ho].
      split.
      * intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      * intros s' Hs'. destruct (leave_outst res st ob s' Hs') as (sb & Hsb & _ & Em & _).
        exact (agrees_mem sb s' Em (Ho sb Hsb)).
  - (* `br` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `br_if` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; split;
      try (intros q y [Eq | []]; injection Eq as _ <-; exact Hs).
    + intros s' Ho. cbn [outst] in Ho. contradiction.
    + intros s' Ho. destruct (u32 c =? 0); cbn [outst] in Ho; subst s'; exact Hs.
  - (* `br_table` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; split;
      try (intros q y [Eq | []]; injection Eq as _ <-; exact Hs).
    + intros s' Ho. cbn [outst] in Ho. contradiction.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `return` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `unreachable` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. contradiction.
  - (* a call *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. intros x Hx. cbn [cmem]. exact (Hcalls (cev s) x Hx).
  - (* `memory.size`, `memory.grow` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. intros x Hx. cbn [cmem]. destruct wm; [exact (Hcalls (cev s) x Hx) | exact (Hs x Hx)].
Qed.

Theorem kept : forall f, list_kept f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr Hs Hm; cbn [run] in Hr.
  - injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; contradiction].
  - destruct ns as [|n r].
    + injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        destruct (node_kept_step f IH n s t1 (ONext s2) E1 Hs
                    (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) (in_or_app _ _ _ (or_introl Hy))))
          as [He1 Ho1].
        destruct (IH r s2 t2 o2 E2 (Ho1 s2 eq_refl)
                    (fun q i y Hi Hy => Hm q i y (plains_rest n r _ Hi) (in_or_app _ _ _ (or_intror Hy))))
          as [He2 Ho2].
        split; [| exact Ho2].
        intros q y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He1 q y Hy) | exact (He2 q y Hy)].
      * injection Hr as <- <-.
        exact (node_kept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)).
      * injection Hr as <- <-.
        exact (node_kept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)).
      * injection Hr as <- <-.
        exact (node_kept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)).
      * injection Hr as <- <-.
        exact (node_kept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)).
Qed.

End Kept.

Print Assumptions kept.

(* ══ A FUNCTION'S WRITES, JUDGED ═══════════════════════════════════════ *)

Definition fin_eqb (f g : fin) : bool :=
  match f, g with
  | FCopy, FCopy => true
  | FFill, FFill => true
  | FLoad o w, FLoad o' w' => (o =? o') && (w =? w')
  | FStore o w, FStore o' w' => (o =? o') && (w =? w')
  | FCall x, FCall y => x =? y
  | _, _ => false
  end.

Lemma fin_eqb_eq : forall f g, fin_eqb f g = true -> f = g.
Proof.
  intros f g H. destruct f, g; cbn [fin_eqb] in H; try discriminate H; try reflexivity.
  - apply andb_prop in H. destruct H as [H1 H2]. apply Z.eqb_eq in H1. apply Z.eqb_eq in H2.
    subst. reflexivity.
  - apply andb_prop in H. destruct H as [H1 H2]. apply Z.eqb_eq in H1. apply Z.eqb_eq in H2.
    subst. reflexivity.
  - apply Z.eqb_eq in H. subst. reflexivity.
Qed.

(* The access GuardPath.v reads at the end of a window is `fi`. *)
Definition fin_is (alloc : Z) (bs rest : list Z) (fi : fin) : bool :=
  match pdec alloc (S (length bs + length rest)) bs rest [] with
  | Some (_, f) => fin_eqb f fi
  | None => false
  end.

(* The instruction at byte `q` is named, as the access it is. *)
Definition named (J : list (nat * fin)) (q : nat) (i : plain) : bool :=
  match last_of i with
  | Some fi => existsb (fun c => Nat.eqb (fst c) q && fin_eqb (snd c) fi) J
  | None => false
  end.

(* Every instruction of the tree that writes memory is named in `J`. *)
Definition covered (tree : list node) (J : list (nat * fin)) : bool :=
  forallb (fun e => if writer (snd e) then named J (fst e) (snd e) else true) (plains tree).

(* The bytes a writer writes are the range GuardPath.v states of it. *)
Lemma wrange_crange : forall i fi stk lo n,
  last_of i = Some fi -> wrange i stk = Some (lo, n) ->
  (needs fi <= length stk)%nat /\ crange fi true stk = Some (lo, n).
Proof.
  intros i fi stk lo n Hl Hw.
  destruct i as [ | l | l | l | g | g | z | z | op | op | op off | op off | | | | ];
    cbn [last_of] in Hl; cbn [wrange] in Hw; try discriminate Hw.
  - destruct (width op) as [w|]; [| discriminate Hl]. injection Hl as <-.
    destruct stk as [|v [|a r]]; try discriminate Hw. injection Hw as <- <-.
    split; [cbn [needs length]; lia | reflexivity].
  - injection Hl as <-. destruct stk as [|n0 [|sr [|d r]]]; try discriminate Hw. injection Hw as <- <-.
    split; [cbn [needs length]; lia | reflexivity].
  - injection Hl as <-. destruct stk as [|n0 [|v [|d r]]]; try discriminate Hw. injection Hw as <- <-.
    split; [cbn [needs length]; lia | reflexivity].
Qed.

(* A byte of a block a call of the allocator returned in this run: the run
   came to an instruction of the tree that calls function `alloc` (byte `q`,
   state `y`) with `sz` on top of the stack, and the byte is one of the
   twelve of the header or the `sz` of the payload at the address that call
   left. *)
Definition in_fresh (O : orc) (alloc : Z) (tree : list node) (tr : trace) (x : Z) : Prop :=
  exists q y sz, In (q, y) tr /\ In q (aposs alloc tree) /\ hd_error (cstk y) = Some sz
    /\ u32 (oval O (cev y) 0%nat) <= x < u32 (oval O (cev y) 0%nat) + PAYLOAD + u32 sz.

(* Every such block lies in the address space. *)
Definition in_space (O : orc) (alloc : Z) (tree : list node) (tr : trace) : Prop :=
  forall q y sz, In (q, y) tr -> In q (aposs alloc tree) -> hd_error (cstk y) = Some sz ->
  u32 (oval O (cev y) 0%nat) + PAYLOAD + u32 sz <= M32.

(* The same of the calls of the allocator the run made BEFORE it had made
   `c` calls: a block one of those returned, and those blocks lying in the
   address space. With `c` the number of calls made at a state the run comes
   to, these are the allocations before that state (the number never goes
   down along a run: GuardWasmFrame.v's `run_calls_rise`). *)
Definition in_fresh_b (O : orc) (alloc : Z) (tree : list node) (tr : trace) (c : nat) (x : Z) : Prop :=
  exists q y sz, In (q, y) tr /\ In q (aposs alloc tree) /\ hd_error (cstk y) = Some sz
    /\ (cev y < c)%nat
    /\ u32 (oval O (cev y) 0%nat) <= x < u32 (oval O (cev y) 0%nat) + PAYLOAD + u32 sz.

Definition in_space_b (O : orc) (alloc : Z) (tree : list node) (tr : trace) (c : nat) : Prop :=
  forall q y sz, In (q, y) tr -> In q (aposs alloc tree) -> hd_error (cstk y) = Some sz ->
  (cev y < c)%nat ->
  u32 (oval O (cev y) 0%nat) + PAYLOAD + u32 sz <= M32.

Lemma in_space_before : forall O alloc tree tr c,
  in_space O alloc tree tr -> in_space_b O alloc tree tr c.
Proof. intros O alloc tree tr c H q y sz Hq Ha Hy _. exact (H q y sz Hq Ha Hy). Qed.

Lemma in_fresh_before : forall O alloc tree tr c x,
  in_fresh_b O alloc tree tr c x -> in_fresh O alloc tree tr x.
Proof.
  intros O alloc tree tr c x (q & y & sz & Hq & Ha & Hy & _ & Hr).
  exists q, y, sz. split; [exact Hq |]. split; [exact Ha |]. split; [exact Hy | exact Hr].
Qed.

Lemma in_space_b_le : forall O alloc tree tr c c',
  (c <= c')%nat -> in_space_b O alloc tree tr c' -> in_space_b O alloc tree tr c.
Proof. intros O alloc tree tr c c' Hle H q y sz Hq Ha Hy Hb. apply (H q y sz Hq Ha Hy). lia. Qed.

Lemma in_fresh_b_le : forall O alloc tree tr c c' x,
  (c <= c')%nat -> in_fresh_b O alloc tree tr c x -> in_fresh_b O alloc tree tr c' x.
Proof.
  intros O alloc tree tr c c' x Hle (q & y & sz & Hq & Ha & Hy & Hb & Hr).
  exists q, y, sz. split; [exact Hq |]. split; [exact Ha |]. split; [exact Hy |]. split; [lia | exact Hr].
Qed.

(* `n` bytes from `lo` are bytes of blocks allocated before the run had made
   `c` calls, or below `H0`. *)
Definition wsafe (O : orc) (alloc H0 : Z) (tree : list node) (tr : trace) (c : nat) (lo n : Z) : Prop :=
  in_space_b O alloc tree tr c ->
  forall z, lo <= z < lo + n -> in_fresh_b O alloc tree tr c z \/ z < H0.

(* The write at byte `fst c`, the access `snd c`: in every run of the tree,
   whenever it is come to with its operands on the stack. The blocks it may
   write are those allocated before it is come to. *)
Definition judged (alloc H0 : Z) (tree : list node) (c : nat * fin) : Prop :=
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    forall x, In (fst c, x) tr ->
    (needs (snd c) <= length (cstk x))%nat ->
    exists lo n, crange (snd c) true (cstk x) = Some (lo, n) /\ wsafe O alloc H0 tree tr (cev x) lo n.

(* The path rule, a statement against a block the path allocated. *)
Lemma judged_path : forall alloc H0 a p tree bs rest k fi,
  incb (poss tree) = true ->
  same_reading alloc a p tree bs rest ->
  path_vc alloc bs rest true (WFresh k) ->
  fin_is alloc bs rest fi = true ->
  judged alloc H0 tree (p, fi).
Proof.
  intros alloc H0 a p tree bs rest k fi Hinc Hsame Hvc Ef.
  destruct (adequate_same alloc a p tree bs rest true (WFresh k) Hinc Hsame Hvc) as (ws' & fi' & Ed' & Hrun).
  unfold fin_is in Ef. rewrite Ed' in Ef. apply fin_eqb_eq in Ef. subst fi'.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx Hn) as (lo & n & Hc & Hsays).
  exists lo, n. split; [exact Hc |].
  cbn [says] in Hsays. destruct Hsays as (q & y & sz & Hq & Ha & Hy & Hins & Hb).
  intros Hsp z Hz. left.
  destruct (Hins (Hsp q y sz Hq Ha Hy Hb)) as [En | [H1 H2]]; [lia |].
  exists q, y, sz. split; [exact Hq |]. split; [exact Ha |]. split; [exact Hy |]. split; [exact Hb |].
  unfold PAYLOAD in *. lia.
Qed.

(* The window the header and the static rules cut out of a body. *)
Definition win (body : list Z) (a p : nat) : list Z := sub body a (p + used_at body p - a).
Definition after (body : list Z) (p : nat) : list Z := skipn (p + used_at body p) body.

(* The header rule, a store into the header of a block the path allocated. *)
Lemma judged_hcert : forall alloc H0 body k a p tree off wd,
  hcert_ok alloc body (HBFresh k, a, p) = true ->
  fresh_at alloc body (HBFresh k, a, p) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  fin_is alloc (win body a p) (after body p) (FStore off wd) = true ->
  judged alloc H0 tree (p, FStore off wd).
Proof.
  intros alloc H0 body k a p tree off wd Hok Hfr Hinc Hsame Ef.
  unfold hcert_ok in Hok. unfold fresh_at, used_at in Hfr. unfold same_at, used_at in Hsame.
  unfold win, after, used_at in Ef.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (header_adequate alloc (HBFresh k) _ _ a p tree Hok Hfr Hinc Hsame)
    as (ws' & f & off' & wd' & Ed' & Eacc & Hlo & Hwd & Hhi & Hall).
  match type of Ed' with
  | pdec _ _ ?W ?R _ = _ =>
      assert (E2 : fin_is alloc W R (FStore off wd) = true) by exact Ef;
      unfold fin_is in E2; rewrite Ed' in E2
  end.
  apply fin_eqb_eq in E2. subst f.
  cbn [acc_of] in Eacc. injection Eacc as <- <-.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hall uo bo O fuel s tr o Hr x Hx Hn) as (adr & Hadr & Hb).
  cbn [addr_at] in Hadr. destruct Hadr as (v & rr & Es).
  cbn [based_run] in Hb. destruct Hb as (q & y & sz & Hq & Ha & Hy & Eadr & Hbf).
  exists (u32 adr + off), wd. split.
  - cbn [snd]. rewrite Es. reflexivity.
  - intros _ z Hz. left. exists q, y, sz. split; [exact Hq |]. split; [exact Ha |]. split; [exact Hy |].
    split; [exact Hbf |].
    rewrite <- Eadr.
    assert (0 <= u32 sz) by (unfold u32; apply Z.mod_pos_bound; unfold M32; lia).
    unfold PAYLOAD. lia.
Qed.

(* The static rule, a store at a constant address below the heap. *)
Lemma judged_scert : forall alloc H0 body a p tree off wd,
  scert_ok alloc H0 body (a, p) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  fin_is alloc (win body a p) (after body p) (FStore off wd) = true ->
  judged alloc H0 tree (p, FStore off wd).
Proof.
  intros alloc H0 body a p tree off wd Hok Hinc Hsame Ef.
  unfold scert_ok in Hok. unfold same_at, used_at in Hsame. unfold win, after, used_at in Ef.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (static_adequate alloc H0 _ _ a p tree Hok Hinc Hsame)
    as (ws' & f & off' & wd' & Ed' & Eacc & Hall).
  match type of Ed' with
  | pdec _ _ ?W ?R _ = _ =>
      assert (E2 : fin_is alloc W R (FStore off wd) = true) by exact Ef;
      unfold fin_is in E2; rewrite Ed' in E2
  end.
  apply fin_eqb_eq in E2. subst f.
  cbn [acc_of] in Eacc. injection Eacc as <- <-.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hall uo bo O fuel s tr o Hr x Hx Hn) as (adr & Hadr & Hlo & Hhi).
  cbn [addr_at] in Hadr. destruct Hadr as (v & rr & Es).
  exists (u32 adr + off), wd. split.
  - cbn [snd]. rewrite Es. reflexivity.
  - intros _ z Hz. right. lia.
Qed.

(* ══ THE WHOLE FUNCTION ════════════════════════════════════════════════ *)

(* What is said of a function. `P`: any bytes at or above `H0` that are in
   no block the run's calls of the allocator returned, and that the calls
   the run makes leave as the run found them. In every run of the function,
   in every state the run comes to an instruction in and in the state it
   ends in, those bytes are what they were when it started. *)
Definition keeps_others (alloc H0 : Z) (tree : list node) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

(* `tree`: a function's tree. `J`: its writing instructions, each with the
   access it is. *)
Theorem writes_kept : forall alloc H0 tree J,
  covered tree J = true ->
  Forall (judged alloc H0 tree) J ->
  keeps_others alloc H0 tree.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow.
  apply (kept uo bo O P (cmem s) Hcalls fuel tree s tr o Hr (fun x _ => eq_refl)).
  intros q i y Hi Hy lo n Ew x Hx Hin.
  unfold covered in Hcov. rewrite forallb_forall in Hcov. specialize (Hcov (q, i) Hi). cbn [fst snd] in Hcov.
  rewrite (wrange_writer i (cstk y) (lo, n) Ew) in Hcov.
  unfold named in Hcov. destruct (last_of i) as [fi|] eqn:El; [| discriminate Hcov].
  apply existsb_exists in Hcov. destruct Hcov as ([q' fi'] & Hc & Eq). cbn [fst snd] in Eq.
  apply andb_prop in Eq. destruct Eq as [Eq Ef]. apply Nat.eqb_eq in Eq. apply fin_eqb_eq in Ef. subst q' fi'.
  rewrite Forall_forall in HJ. pose proof (HJ (q, fi) Hc) as Hj. unfold judged in Hj. cbn [fst snd] in Hj.
  destruct (wrange_crange i fi (cstk y) lo n El Ew) as [Hn Hc'].
  destruct (Hj uo bo O fuel s tr o Hr y Hy Hn) as (lo' & n' & Hc'' & Hsafe).
  rewrite Hc' in Hc''. injection Hc'' as <- <-.
  destruct (Hsafe (in_space_before O alloc tree tr _ Hsp) x Hin) as [Hf | Hl].
  - exact (Hfresh x Hx (in_fresh_before O alloc tree tr _ x Hf)).
  - specialize (Hlow x Hx). lia.
Qed.

Print Assumptions writes_kept.

(* Bytes read the same are the same number. *)
Lemma mle_ext : forall m m' n a,
  (forall x, a <= x < a + Z.of_nat n -> m x = m' x) -> mle m n a = mle m' n a.
Proof.
  intros m m' n. induction n as [|n IH]; intros a H; cbn [mle]; [reflexivity |].
  unfold mbyte. rewrite (H a ltac:(lia)). rewrite (IH (a + 1)); [reflexivity |].
  intros x Hx. apply H. lia.
Qed.

(* `live`: blocks, each its address and the length of its payload. When the
   calls the run makes leave their bytes alone, the allocator hands out none
   of their bytes, and they lie at or above `H0`: in every state of every
   run of the function each of them holds the bytes it held, and so the
   length its header holds. *)
Corollary length_words_kept : forall alloc H0 tree J,
  covered tree J = true ->
  Forall (judged alloc H0 tree) J ->
  forall uo bo O fuel s tr o (live : list (Z * Z)),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k B len x, In (B, len) live -> u32 B <= x < u32 B + PAYLOAD + len -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall B len x, In (B, len) live -> u32 B <= x < u32 B + PAYLOAD + len -> ~ in_fresh O alloc tree tr x) ->
    (forall B len, In (B, len) live -> H0 <= u32 B) ->
    forall q y, In (q, y) tr ->
    forall B len, In (B, len) live -> 0 <= len ->
      (forall x, u32 B <= x < u32 B + PAYLOAD + len -> cmem y x = cmem s x)
      /\ mload (cmem y) 40 (u32 B + 4) = mload (cmem s) 40 (u32 B + 4).
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o live Hr Hcalls Hsp Hfresh Hlow q y Hy B len Hb Hlen.
  pose (P := fun x : Z => exists B' len', In (B', len') live /\ u32 B' <= x < u32 B' + PAYLOAD + len').
  assert (HK : (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
               /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x)).
  { apply (writes_kept alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr).
    - intros k x (B' & len' & Hin & Hx). exact (Hcalls k B' len' x Hin Hx).
    - exact Hsp.
    - intros x (B' & len' & Hin & Hx). exact (Hfresh B' len' x Hin Hx).
    - intros x (B' & len' & Hin & Hx). specialize (Hlow B' len' Hin). lia. }
  destruct HK as [He _].
  assert (Hall : forall x, u32 B <= x < u32 B + PAYLOAD + len -> cmem y x = cmem s x).
  { intros x Hx. apply (He q y Hy x). exists B, len. split; assumption. }
  split; [exact Hall |].
  unfold mload. change (40 =? 40) with true. cbv iota.
  apply mle_ext. intros x Hx. apply Hall. change (Z.of_nat 4) with 4 in Hx. unfold PAYLOAD. lia.
Qed.

Print Assumptions length_words_kept.

(* ══ WRITES TO THE HEADER OF A BLOCK A LOCAL HOLDS ═════════════════════ *)

(* Most functions that write memory write, among the rest, the twelve bytes
   at an address a local holds: a count, a length, a capacity. That is the
   header rule's statement for a local (`HBLocal`, `HBWrap`). Named with the
   local, such a write joins the class: the function then leaves alone every
   byte that is in none of the THREE places -- a block the run's own calls
   of the allocator returned, below the heap, the twelve bytes at an address
   a named local held when the write was come to.

   Nothing here says the local holds a block: the statement is where the
   function may write, in the function's own terms. With the reader's word
   that the named locals hold blocks, it says the function changes no byte
   of any payload it did not allocate. *)
Definition held (b : hbase) (x : cst) (z : Z) : Prop :=
  match b with
  | HBLocal l => u32 (cloc x l) <= z < u32 (cloc x l) + 12
  | HBWrap l => u32 (u64 (cloc x l) mod M32) <= z < u32 (u64 (cloc x l) mod M32) + 12
  | HBFresh _ => False
  end.

Definition wsafe_h (O : orc) (alloc H0 : Z) (tree : list node) (tr : trace) (ob : option hbase)
    (x : cst) (lo n : Z) : Prop :=
  in_space_b O alloc tree tr (cev x) ->
  forall z, lo <= z < lo + n ->
    in_fresh_b O alloc tree tr (cev x) z \/ z < H0 \/ match ob with Some b => held b x z | None => False end.

(* A write, the access it is, and the local whose block's header it may be. *)
Definition wcert : Type := (nat * fin * option hbase)%type.

Definition judged_h (alloc H0 : Z) (tree : list node) (c : wcert) : Prop :=
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    forall x, In (fst (fst c), x) tr ->
    (needs (snd (fst c)) <= length (cstk x))%nat ->
    exists lo n, crange (snd (fst c)) true (cstk x) = Some (lo, n)
                 /\ wsafe_h O alloc H0 tree tr (snd c) x lo n.

Lemma judged_plain : forall alloc H0 tree p fi,
  judged alloc H0 tree (p, fi) -> judged_h alloc H0 tree (p, fi, None).
Proof.
  intros alloc H0 tree p fi Hj uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hj uo bo O fuel s tr o Hr x Hx Hn) as (lo & n & Hc & Hs).
  exists lo, n. split; [exact Hc |]. intros Hsp z Hz.
  destruct (Hs Hsp z Hz) as [Hf | Hl]; [left; exact Hf | right; left; exact Hl].
Qed.

(* The header rule, a store into the twelve bytes at what a local holds. *)
Lemma judged_held : forall alloc H0 body b a p tree off wd,
  (match b with HBFresh _ => False | _ => True end) ->
  hcert_ok alloc body (b, a, p) = true ->
  fresh_at alloc body (b, a, p) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  fin_is alloc (win body a p) (after body p) (FStore off wd) = true ->
  judged_h alloc H0 tree (p, FStore off wd, Some b).
Proof.
  intros alloc H0 body b a p tree off wd Hb0 Hok Hfr Hinc Hsame Ef.
  unfold hcert_ok in Hok. unfold fresh_at, used_at in Hfr. unfold same_at, used_at in Hsame.
  unfold win, after, used_at in Ef.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (header_adequate alloc b _ _ a p tree Hok Hfr Hinc Hsame)
    as (ws' & f & off' & wd' & Ed' & Eacc & Hlo & Hwd & Hhi & Hall).
  match type of Ed' with
  | pdec _ _ ?W ?R _ = _ =>
      assert (E2 : fin_is alloc W R (FStore off wd) = true) by exact Ef;
      unfold fin_is in E2; rewrite Ed' in E2
  end.
  apply fin_eqb_eq in E2. subst f.
  cbn [acc_of] in Eacc. injection Eacc as <- <-.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hall uo bo O fuel s tr o Hr x Hx Hn) as (adr & Hadr & Hb).
  cbn [addr_at] in Hadr. destruct Hadr as (v & rr & Es).
  exists (u32 adr + off), wd. split.
  - cbn [fst snd]. rewrite Es. reflexivity.
  - intros _ z Hz. right. right. cbn [snd].
    destruct b as [l | l | k]; [| | contradiction]; cbn [based_run] in Hb; cbn [held]; subst adr; lia.
Qed.

(* What is said of a function some of whose writes are named with a local
   (`J`). `P`: bytes as in `keeps_others` that are, besides, never among the
   twelve at an address a named local holds when its write is come to. *)
Definition keeps_but_held (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c b, In c J -> snd c = Some b ->
       forall y, In (fst (fst c), y) tr -> forall z, P z -> ~ held b y z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_held : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  keeps_but_held alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow Hheld.
  apply (kept uo bo O P (cmem s) Hcalls fuel tree s tr o Hr (fun x _ => eq_refl)).
  intros q i y Hi Hy lo n Ew x Hx Hin.
  unfold covered in Hcov. rewrite forallb_forall in Hcov. specialize (Hcov (q, i) Hi). cbn [fst snd] in Hcov.
  rewrite (wrange_writer i (cstk y) (lo, n) Ew) in Hcov.
  unfold named in Hcov. destruct (last_of i) as [fi|] eqn:El; [| discriminate Hcov].
  apply existsb_exists in Hcov. destruct Hcov as ([q' fi'] & Hc & Eq). cbn [fst snd] in Eq.
  apply andb_prop in Eq. destruct Eq as [Eq Ef]. apply Nat.eqb_eq in Eq. apply fin_eqb_eq in Ef. subst q' fi'.
  apply in_map_iff in Hc. destruct Hc as ([[q' fi'] ob] & E & Hc). cbn [fst] in E.
  injection E as E1 E2. subst q' fi'.
  rewrite Forall_forall in HJ. pose proof (HJ (q, fi, ob) Hc) as Hj. unfold judged_h in Hj. cbn [fst snd] in Hj.
  destruct (wrange_crange i fi (cstk y) lo n El Ew) as [Hn Hc'].
  destruct (Hj uo bo O fuel s tr o Hr y Hy Hn) as (lo' & n' & Hc'' & Hsafe).
  rewrite Hc' in Hc''. injection Hc'' as <- <-.
  destruct (Hsafe (in_space_before O alloc tree tr _ Hsp) x Hin) as [Hf | [Hl | Hh]].
  - exact (Hfresh x Hx (in_fresh_before O alloc tree tr _ x Hf)).
  - specialize (Hlow x Hx). lia.
  - destruct ob as [b|]; [| contradiction].
    exact (Hheld (q, fi, Some b) b Hc eq_refl y Hy x Hx Hh).
Qed.

Print Assumptions writes_kept_held.

(* ══ AN EXAMPLE ════════════════════════════════════════════════════════ *)

(* GuardPathAdequate.v's function (`ex_tree2`): it reads a length, asks the
   allocator for a block of that size and copies into it. Its one writing
   instruction is the `memory.copy` at byte 23, and the path rule's statement
   of it is against the block the path allocated. So, however it is run, it
   changes no byte outside the blocks its calls of the allocator return but
   through those calls. *)
Example the_copy_is_its_only_write : covered ex_tree2 [(23%nat, FCopy)] = true.
Proof. vm_compute. reflexivity. Qed.

Example the_copy_is_judged : judged 7 0 ex_tree2 (23%nat, FCopy).
Proof.
  apply (judged_path 7 0 0 23 ex_tree2 ex_window [] 0 FCopy).
  - vm_compute. reflexivity.
  - exact the_two_readings_are_the_same.
  - exact copy_into_fresh_block_written.
  - vm_compute. reflexivity.
Qed.

Example a_function_that_writes_only_what_it_allocated :
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel ex_tree2 s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O 7 ex_tree2 tr ->
    (forall x, P x -> ~ in_fresh O 7 ex_tree2 tr x) ->
    (forall x, P x -> 0 <= x) ->
    forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x.
Proof.
  intros uo bo O fuel s tr o P Hr Hc Hsp Hf Hlow.
  exact (proj1 (writes_kept 7 0 ex_tree2 [(23%nat, FCopy)] the_copy_is_its_only_write
                  (Forall_cons _ the_copy_is_judged (Forall_nil _))
                  uo bo O fuel s tr o P Hr Hc Hsp Hf Hlow)).
Qed.

(* Controls. A list that leaves the copy out does not cover the function;
   neither does one that names it as another access. *)
Example a_write_left_out_is_not_covered : covered ex_tree2 [] = false.
Proof. vm_compute. reflexivity. Qed.

Example a_write_named_as_another_access_is_not_covered :
  covered ex_tree2 [(23%nat, FFill)] = false.
Proof. vm_compute. reflexivity. Qed.
