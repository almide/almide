(* Almide trust spine — the routine that makes an empty keyed table's tree,
   as it ships.

   Called with the room wanted, it asks the allocator for a block of 24
   bytes and sixteen for each node of that room and one, fills forty bytes
   from twelve past the block's address with zero (the six words before the
   nodes -- among them the root at +24 and the count at +28 -- and slot 0),
   writes the mark of a tree at +16 and the room at +32, and returns the
   block.

   `mnew_tree al` is its 22 instructions, with the function it calls. It
   holds no loop: what every run does is what GuardPartEval.v's `evals`
   computes of it.

     mnew_ends    of every run from an empty stack that ends in a state: the
                  state -- the block the allocator answered returned, the
                  memory the allocator left with those forty bytes zero and
                  the two words written -- and exactly the call made, with
                  the size handed, the memory and the count of calls there.
     mnew_halts   with more fuel than it has instructions, the run ends in a
                  state.
     new_tab_ok   when the forty bytes lie in the address space, the memory
                  it ends in meets GuardPartInsFrame.v's premise with the
                  count 0 (`tab_ok 0`: the count word 0, the root word 0,
                  the child words of slot 0 both 0), the room word holds the
                  room it was called with, and no byte outside those forty
                  is written.

   So `tab_ok 0`, the part of GuardPartInsFrame.v's premise that is about the
   table's words, is met by the table this routine makes, and `mset_frame`
   says the routine that puts a key keeps it. The other part, that the slots
   lie in the address space (`arr_fits`), is a premise apart. Called with a
   room of one or more it meets the premise with the room, `tab_room 0`
   (GuardPartTabRoom.v, `new_tab_room`); called with a room of 0 it does
   not, and the puts that follow write past the block and lose slots.

   NOT SAID: what the allocator does (its call returns anything and leaves
   any memory); that the block it answers lies in the address space (the
   premise of `new_tab_ok`) or holds room for the nodes asked for; that
   nothing else writes the table between this routine and the next that
   reads it. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel
  GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame.
Import ListNotations.
Open Scope Z_scope.

Definition mnew_tree (al : Z) : list node :=
  [NPlain 0 (QConst 24); NPlain 2 (QGet 0); NPlain 4 (QConst 1); NPlain 6 (QBin 106); NPlain 7 (QConst 4);
   NPlain 9 (QBin 116); NPlain 10 (QBin 106); NCall 11 al 1 1; NPlain 13 (QSet 1); NPlain 15 (QGet 1);
   NPlain 17 (QConst 12); NPlain 19 (QBin 106); NPlain 20 (QConst 0); NPlain 22 (QConst 40); NPlain 24 QFill;
   NPlain 27 (QGet 1); NPlain 29 (QConst 4294967295); NPlain 31 (QStore 54 16); NPlain 34 (QGet 1);
   NPlain 36 (QGet 0); NPlain 38 (QStore 54 32); NPlain 41 (QGet 1)].

(* ── the numbers ── *)

(* The size asked for: the 24 bytes before the nodes, and sixteen for each
   node of the room and one. *)
Definition mn_size (cap : Z) : Z := add32 24 (shl32 (add32 cap 1) 4).

(* The memory it leaves: forty bytes from twelve past the block zero, the
   mark at +16, the room at +32. *)
Definition mn_mem (M : Z -> Z) (r cap : Z) : Z -> Z :=
  mstore (mstore (mfill M (u32 (add32 r 12)) 0 (u32 40)) 4 (u32 r + 16) 4294967295) 4 (u32 r + 32) cap.

Section MNew.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition mnew_post (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let r := oval O ev 0%nat in
  map cstk (calls_at tr 11) = [[mn_size (loc 0)]]
  /\ map cmem (calls_at tr 11) = [mem] /\ map cev (calls_at tr 11) = [ev]
  /\ o = ONext s' /\ cstk s' = [r] /\ cmem s' = mn_mem (omem O ev) r (loc 0)
  /\ cglo s' = oglo O ev /\ cev s' = S ev.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 mnew_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mnew_post mn_size mn_mem add32 sub32 mul32 shl32 word].

Theorem mnew_ends : forall al f s tr o,
  run uo bo O f (mnew_tree al) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' -> mnew_post (cloc s) (cmem s) (cglo s) (cev s) tr o s'.
Proof.
  intros al f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk] in Hs. subst stk.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (mnew_tree al) _ tr o
                (eq_refl : loopfree (mnew_tree al) = true) E Ho) as Ev.
  clear E Ho. cbn [cloc cmem cglo cev]. revert Ev. ev_norm.
  intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- <-].
  cbn [outst] in Hs'. subst. ev_norm. repeat split.
Qed.

(* With more fuel than its 22 instructions, a run from an empty stack ends in
   a state, at its end. *)
Theorem mnew_halts : forall al s, cstk s = [] ->
  forall f, (22 < f)%nat -> exists tr s', run uo bo O f (mnew_tree al) s = (tr, ONext s').
Proof.
  intros al [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  rewrite (evals_run uo bo O f (mnew_tree al) _ (eq_refl : loopfree (mnew_tree al) = true) Hf).
  ev_norm. eexists; eexists; reflexivity.
Qed.

End MNew.

Print Assumptions mnew_ends.
Print Assumptions mnew_halts.

(* ── the table it makes meets the premise ── *)

(* A word of bytes filled with zero. *)
Lemma filled_word : forall M d n a, d <= a -> a + 4 <= d + n -> word (mfill M d 0 n) a = 0.
Proof.
  intros M d n a H1 H2.
  assert (B : forall x, a <= x < a + 4 -> mfill M d 0 n x = (fun _ : Z => 0) x).
  { intros x Hx. unfold mfill.
    replace ((d <=? x) && (x <? d + n)) with true
      by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
    reflexivity. }
  rewrite (word_ext _ _ a B). reflexivity.
Qed.

Lemma filled_out : forall M d v n a, ~ (d <= a < d + n) -> mfill M d v n a = M a.
Proof.
  intros M d v n a H. unfold mfill.
  replace ((d <=? a) && (a <? d + n)) with false; [reflexivity |].
  symmetry. apply andb_false_iff.
  destruct (Z.leb_spec d a) as [H1 | H1]; [right; apply Z.ltb_ge; lia | left; reflexivity].
Qed.

Theorem new_tab_ok : forall M r cap, u32 r + 52 <= M32 ->
  tab_ok 0 r (mn_mem M r cap)
  /\ word (mn_mem M r cap) (u32 r + 32) = u32 cap
  /\ (forall a, ~ (u32 r + 12 <= a < u32 r + 52) -> mn_mem M r cap a = M a).
Proof.
  intros M r cap HB. pose proof (u32_range r) as Br.
  assert (E1 : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  unfold mn_mem. rewrite E1. change (u32 40) with 40.
  split; [| split].
  - split; [| split].
    + rewrite !wout by lia. apply filled_word; lia.
    + intros i Hi. assert (i = 0) by lia. subst i.
      rewrite !wout by lia. rewrite !filled_word by lia. lia.
    + rewrite !wout by lia. rewrite filled_word by lia. lia.
  - rewrite wat. reflexivity.
  - intros a Ha. rewrite !stored_out by lia. apply filled_out. lia.
Qed.

Print Assumptions new_tab_ok.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Definition module_mnews (wasm : list Z) (f al : Z) : Prop :=
  exists rho, module_tree wasm f = Some (repos rho (mnew_tree al)).

(* Of a function of the module that IS the routine: every run from an empty
   stack that ends in a state ends as `mnew_post` says (its trace the
   routine's, the bytes its instructions start at aside), there is such a
   run with more fuel than 22, and when the forty bytes from twelve past the
   block the allocator answered lie in the address space, the memory it ends
   in meets the premise with the count 0. *)
Theorem module_mnew_made : forall wasm f al,
  module_mnews wasm f al ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' ->
       (exists rho tr0, tr = map (rl rho) tr0 /\ mnew_post O (cloc s) (cmem s) (cglo s) (cev s) tr0 o s')
       /\ (u32 (oval O (cev s) 0%nat) + 52 <= M32 ->
           cstk s' = [oval O (cev s) 0%nat]
           /\ tab_ok 0 (oval O (cev s) 0%nat) (cmem s')
           /\ word (cmem s') (u32 (oval O (cev s) 0%nat) + 32) = u32 (cloc s 0)
           /\ forall a, ~ (u32 (oval O (cev s) 0%nat) + 12 <= a < u32 (oval O (cev s) 0%nat) + 52) ->
                cmem s' a = omem O (cev s) a))
    /\ ((22 < fuel)%nat -> exists tr s', run uo bo O fuel tree s = (tr, ONext s')).
Proof.
  intros wasm f al (rho & Ht) tree Ht' uo bo O fuel s Hs.
  assert (Et : tree = repos rho (mnew_tree al)) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - intros tr o E s' Hs'. rewrite run_repos in E.
    destruct (run uo bo O fuel (mnew_tree al) s) as [tr0 o0] eqn:E0. injection E as <- <-.
    pose proof (mnew_ends uo bo O al fuel s tr0 o0 E0 Hs s' Hs') as P. split.
    + exists rho, tr0. split; [reflexivity | exact P].
    + intros HB. unfold mnew_post in P. cbv zeta in P.
      destruct P as (_ & _ & _ & _ & Hstk & Hm & _).
      destruct (new_tab_ok (omem O (cev s)) (oval O (cev s) 0%nat) (cloc s 0) HB) as (T1 & T2 & T3).
      rewrite Hm. split; [exact Hstk |]. split; [exact T1 |]. split; [exact T2 | exact T3].
  - intros Hf. rewrite run_repos.
    destruct (mnew_halts uo bo O al s Hs fuel Hf) as (tr0 & s0 & E). rewrite E. cbv beta iota.
    eexists. eexists. reflexivity.
Qed.

(* A candidate: the function and the allocator it calls. *)
Definition ncand : Type := (Z * Z)%type.

Definition mnews_all (wasm : list Z) (cs : list ncand) : list (ncand * bool) :=
  let MT := module_trees wasm in
  map (fun c => match c with (f, al) => (c, same_upto MT (mnew_tree al) f) end) cs.

Theorem mnews_all_sound : forall wasm cs f al,
  In ((f, al), true) (mnews_all wasm cs) -> module_mnews wasm f al.
Proof.
  intros wasm cs f al H. unfold mnews_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  exact (same_upto_is wasm _ f E).
Qed.

Print Assumptions module_mnew_made.
Print Assumptions mnews_all_sound.
