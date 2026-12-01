(* Almide trust spine — the routine a string is printed through, as it ships.

   Six instructions: the address past the string's twelve-byte header, the
   word at its +4, and one call of two values that leaves none.

     local.get 0; i32.const 12; i32.add; local.get 0; i32.load offset=4; call c

   `say_tree c` is that list. What is proved of it, on the reference run of
   GuardWasmRef.v:

     say_hands   in every run from an empty stack, what stands at the call
                 is the address twelve past the routine's argument and the
                 32-bit word at the argument's +4, the memory being as the
                 routine was entered with (it writes nothing); a run that
                 ends in a state ends in the one the call left, with nothing
                 on the stack.
     say_halts   with more than six of fuel, the run ends in a state.

   NOT SAID: that the argument is a string, or what the function called does
   with the two values. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy.
Import ListNotations.
Open Scope Z_scope.

Section Say.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition say_seg : list (nat * plain) :=
  [(0%nat, QGet 0); (2%nat, QConst 12); (4%nat, QBin 106); (5%nat, QGet 0); (7%nat, QLoad 40 4)].

Definition say_tree (c : Z) : list node := plains_of say_seg ++ [NCall 10 c 2 0].

(* The two values it hands on: the length word, and under it the address of
   the bytes. *)
Definition say_len (loc mem : Z -> Z) : Z := mle mem 4 (u32 (loc 0) + 4).
Definition say_ptr (loc : Z -> Z) : Z := (u32 (loc 0) + u32 12) mod M32.

Lemma say_steps : forall loc mem glo ev,
  psteps uo bo say_seg (mkC loc [] mem glo ev)
  = Some (mkC loc [say_len loc mem; say_ptr loc] mem glo ev).
Proof. reflexivity. Qed.

Theorem say_hands : forall c f s tr o,
  run uo bo O f (say_tree c) s = (tr, o) -> cstk s = [] ->
  (forall y, In (10%nat, y) tr ->
     cstk y = [say_len (cloc s) (cmem s); say_ptr (cloc s)] /\ cmem y = cmem s /\ cev y = cev s)
  /\ (forall s', outst o s' ->
        o = ONext s' /\ cstk s' = [] /\ cmem s' = omem O (cev s) /\ cglo s' = oglo O (cev s)
        /\ cev s' = S (cev s)).
Proof.
  intros c f [loc stk mem glo ev] tr o E Hs. cbn [cstk] in Hs. subst stk. cbn [cloc cmem cev].
  unfold say_tree in E.
  destruct (run_seg uo bo O say_seg _ f _ tr o E) as [[Hin Ho] | (s1 & f1 & ta & tb & Hp & _ & Hr & -> & Hin)].
  { split.
    - intros y Hy. apply Hin in Hy. cbn [say_seg map fst] in Hy.
      repeat (destruct Hy as [Hy | Hy]; [discriminate Hy |]). destruct Hy.
    - intros s' Hs'. destruct Ho as [-> | ->]; destruct Hs'. }
  rewrite say_steps in Hp.
  pose proof (f_equal (fun z => match z with Some w => w | None => s1 end) Hp) as Hq. cbv beta iota in Hq.
  subst s1.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as <- <- |].
  { split.
    - intros y Hy. rewrite app_nil_r in Hy. apply Hin in Hy. cbn [say_seg map fst] in Hy.
      repeat (destruct Hy as [Hy | Hy]; [discriminate Hy |]). destruct Hy.
    - intros s' []. }
  cbn [run node_run cstk length Nat.leb cloc cmem cglo cev] in Hr.
  destruct f1 as [|f1]; cbn [run] in Hr; injection Hr as <- <-.
  - split.
    + intros y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy].
      * apply Hin in Hy. cbn [say_seg map fst] in Hy.
        repeat (destruct Hy as [Hy | Hy]; [discriminate Hy |]). destruct Hy.
      * cbn [app] in Hy. destruct Hy as [Hy | []]. injection Hy as <-. cbn [cstk cmem cev]. repeat split.
    + intros s' [].
  - split.
    + intros y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy].
      * apply Hin in Hy. cbn [say_seg map fst] in Hy.
        repeat (destruct Hy as [Hy | Hy]; [discriminate Hy |]). destruct Hy.
      * cbn [app] in Hy. destruct Hy as [Hy | []]. injection Hy as <-. cbn [cstk cmem cev]. repeat split.
    + intros s' Hs'. cbn [outst] in Hs'. subst s'. cbn [cstk cmem cglo cev results map seq skipn app].
      repeat split.
Qed.

Theorem say_halts : forall c s, cstk s = [] ->
  forall f, (6 < f)%nat -> exists tr s', run uo bo O f (say_tree c) s = (tr, ONext s').
Proof.
  intros c [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  do 7 (destruct f as [|f]; [lia |]). eexists. eexists. reflexivity.
Qed.

End Say.

Print Assumptions say_hands.
Print Assumptions say_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, calling function `c`. *)
Definition module_says (wasm : list Z) (f c : Z) : Prop := module_tree wasm f = Some (say_tree c).

Theorem module_say_hands : forall wasm f c,
  module_says wasm f c ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       (forall y, In (10%nat, y) tr ->
          cstk y = [say_len (cloc s) (cmem s); say_ptr (cloc s)] /\ cmem y = cmem s /\ cev y = cev s)
       /\ (forall s', outst o s' ->
             o = ONext s' /\ cstk s' = [] /\ cmem s' = omem O (cev s) /\ cglo s' = oglo O (cev s)
             /\ cev s' = S (cev s)))
    /\ ((6 < fuel)%nat -> exists tr s', run uo bo O fuel tree s = (tr, ONext s')).
Proof.
  intros wasm f c Ht tree Ht' uo bo O fuel s Hs. unfold module_says in Ht. rewrite Ht in Ht'.
  injection Ht' as <-. split.
  - intros tr o E. exact (say_hands uo bo O c fuel s tr o E Hs).
  - intros Hf. exact (say_halts uo bo O c s Hs fuel Hf).
Qed.

Definition says_all (wasm : list Z) (fs : list (Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun fc => (fst fc, snd fc,
                  match tab MT (fst fc) with Some t => tree_eqb t (say_tree (snd fc)) | None => false end)) fs.

Theorem says_all_sound : forall wasm fs f c,
  In (f, c, true) (says_all wasm fs) -> module_says wasm f c.
Proof.
  intros wasm fs f c H. unfold says_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' c'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply tree_eqb_eq in E. subst t.
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

(* The same, AND the function it calls is the print routine of
   GuardPartPrint.v (writing to descriptor `fd`, its iovec at `park`): the
   kernel compares that function's tree too. What the print routine hands
   the host is GuardPartPrint.v's `module_print_hands`, of its run from an
   empty stack; that run is not joined to this routine's here. *)
Definition says_print (wasm : list Z) (cs : list (Z * Z * Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun q => match q with
                | (f, c, fd, park) =>
                    (f, c, match tab MT f with Some t => tree_eqb t (say_tree c) | None => false end
                           && prints_one MT (c, fd, park))
                end) cs.

Theorem says_print_sound : forall wasm cs f c,
  In (f, c, true) (says_print wasm cs) ->
  module_says wasm f c /\ exists fd park, module_prints wasm c fd park.
Proof.
  intros wasm cs f c H. unfold says_print in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[f' c'] fd] park] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2]. split.
  - destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E1].
    apply tree_eqb_eq in E1. subst t.
    exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
  - exists fd, park. unfold prints_one in E2.
    destruct (tab (module_trees wasm) c) as [t|] eqn:Et; [| discriminate E2].
    apply andb_prop in E2. destruct E2 as [E2 E4]. apply andb_prop in E2. destruct E2 as [E2 E3].
    apply tree_eqb_eq in E2. subst t. apply Z.leb_le in E3. apply Z.leb_le in E4.
    split; [| split; assumption].
    exact (module_trees_sound wasm c _ (tab_in (module_trees wasm) c _ Et)).
Qed.

Print Assumptions module_say_hands.
Print Assumptions says_all_sound.
Print Assumptions says_print_sound.
