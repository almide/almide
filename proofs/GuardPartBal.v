(* Almide trust spine — the routine that sets a node's height and turns it
   when it leans, as it ships.

   The keyed table's tree is kept balanced by one routine, called with the
   table `t` and a node's slot `x`: it writes the node's height (one more
   than the taller of its two children's), and then

     the left side higher by more than one   if the left child itself leans
                                             right, it calls the one rotation
                                             on (t, the left child) and puts
                                             what that returns in the node's
                                             left field; then it returns what
                                             the other rotation returns on
                                             (t, x);
     the right side higher by more than one  the same with left and right,
                                             and the two rotations, swapped;
     neither                                 it returns `x`.

   `bal_tree ra rb` is the routine's 160 instructions, `ra` and `rb` the two
   functions it calls. It holds no loop, so what every run of it does is what
   GuardPartEval.v's `evals` computes; here that is read off, case by case:

     bal_ends    of every run that ends in a state, from whatever stack (a
                 caller's call does not fix the callee's stack): the
                 state (what is on the stack, the memory, the count of
                 calls), and exactly which calls were made -- at each, the
                 two values handed (the table, and the left child, the right
                 child or the node), the memory, the globals and the count
                 of calls as they stood there.
     bal_halts   with more fuel than it has instructions, the run ends in a
                 state.

   NOT SAID: what the functions it calls are or do (on the reference run a
   call returns anything and leaves any memory); that the slots are a tree's. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos.
Import ListNotations.
Open Scope Z_scope.

Definition bal_tree (ra rb : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QGet 1); NPlain 4 (QConst 4); NPlain 6 (QBin 116); NPlain 7 (QBin 106);
   NPlain 8 (QLoad 40 40); NPlain 11 (QConst 4); NPlain 13 (QBin 116); NPlain 14 (QGet 0); NPlain 16
   (QBin 106); NPlain 17 (QLoad 40 48); NPlain 20 (QSet 3); NPlain 22 (QGet 0); NPlain 24 (QGet 1);
   NPlain 26 (QConst 4); NPlain 28 (QBin 116); NPlain 29 (QBin 106); NPlain 30 (QLoad 40 44); NPlain 33
   (QConst 4); NPlain 35 (QBin 116); NPlain 36 (QGet 0); NPlain 38 (QBin 106); NPlain 39 (QLoad 40 48);
   NPlain 42 (QSet 4); NPlain 44 (QGet 0); NPlain 46 (QGet 1); NPlain 48 (QConst 4); NPlain 50 (QBin
   116); NPlain 51 (QBin 106); NPlain 52 (QGet 3); NPlain 54 (QGet 4); NPlain 56 (QGet 3); NPlain 58
   (QGet 4); NPlain 60 (QBin 75); NPlain 61 QSelect; NPlain 62 (QConst 1); NPlain 64 (QBin 106); NPlain
   65 (QStore 54 48); NPlain 68 (QGet 0); NPlain 70 (QGet 1); NPlain 72 (QConst 4); NPlain 74 (QBin
   116); NPlain 75 (QBin 106); NPlain 76 (QLoad 40 40); NPlain 79 (QConst 4); NPlain 81 (QBin 116);
   NPlain 82 (QGet 0); NPlain 84 (QBin 106); NPlain 85 (QLoad 40 48); NPlain 88 (QGet 0); NPlain 90
   (QGet 1); NPlain 92 (QConst 4); NPlain 94 (QBin 116); NPlain 95 (QBin 106); NPlain 96 (QLoad 40 44);
   NPlain 99 (QConst 4); NPlain 101 (QBin 116); NPlain 102 (QGet 0); NPlain 104 (QBin 106); NPlain 105
   (QLoad 40 48); NPlain 108 (QBin 107); NPlain 109 (QSet 5); NPlain 111 (QGet 5); NPlain 113 (QConst
   1); NPlain 115 (QBin 74); NIf 116 false false [NPlain 118 (QGet 0); NPlain 120 (QGet 1); NPlain 122
   (QConst 4); NPlain 124 (QBin 116); NPlain 125 (QBin 106); NPlain 126 (QLoad 40 40); NPlain 129 (QSet
   2); NPlain 131 (QGet 0); NPlain 133 (QGet 2); NPlain 135 (QConst 4); NPlain 137 (QBin 116); NPlain
   138 (QBin 106); NPlain 139 (QLoad 40 40); NPlain 142 (QConst 4); NPlain 144 (QBin 116); NPlain 145
   (QGet 0); NPlain 147 (QBin 106); NPlain 148 (QLoad 40 48); NPlain 151 (QGet 0); NPlain 153 (QGet 2);
   NPlain 155 (QConst 4); NPlain 157 (QBin 116); NPlain 158 (QBin 106); NPlain 159 (QLoad 40 44); NPlain
   162 (QConst 4); NPlain 164 (QBin 116); NPlain 165 (QGet 0); NPlain 167 (QBin 106); NPlain 168 (QLoad
   40 48); NPlain 171 (QBin 73); NIf 172 false false [NPlain 174 (QGet 0); NPlain 176 (QGet 1); NPlain
   178 (QConst 4); NPlain 180 (QBin 116); NPlain 181 (QBin 106); NPlain 182 (QGet 0); NPlain 184 (QGet
   2); NCall 186 ra 2 1; NPlain 188 (QStore 54 40)] []; NPlain 192 (QGet 0); NPlain 194 (QGet 1); NCall
   196 rb 2 1; NReturn 198] []; NPlain 200 (QGet 5); NPlain 202 (QConst 4294967295); NPlain 204 (QBin
   72); NIf 205 false false [NPlain 207 (QGet 0); NPlain 209 (QGet 1); NPlain 211 (QConst 4); NPlain 213
   (QBin 116); NPlain 214 (QBin 106); NPlain 215 (QLoad 40 44); NPlain 218 (QSet 2); NPlain 220 (QGet
   0); NPlain 222 (QGet 2); NPlain 224 (QConst 4); NPlain 226 (QBin 116); NPlain 227 (QBin 106); NPlain
   228 (QLoad 40 44); NPlain 231 (QConst 4); NPlain 233 (QBin 116); NPlain 234 (QGet 0); NPlain 236
   (QBin 106); NPlain 237 (QLoad 40 48); NPlain 240 (QGet 0); NPlain 242 (QGet 2); NPlain 244 (QConst
   4); NPlain 246 (QBin 116); NPlain 247 (QBin 106); NPlain 248 (QLoad 40 40); NPlain 251 (QConst 4);
   NPlain 253 (QBin 116); NPlain 254 (QGet 0); NPlain 256 (QBin 106); NPlain 257 (QLoad 40 48); NPlain
   260 (QBin 73); NIf 261 false false [NPlain 263 (QGet 0); NPlain 265 (QGet 1); NPlain 267 (QConst 4);
   NPlain 269 (QBin 116); NPlain 270 (QBin 106); NPlain 271 (QGet 0); NPlain 273 (QGet 2); NCall 275 rb
   2 1; NPlain 277 (QStore 54 44)] []; NPlain 281 (QGet 0); NPlain 283 (QGet 1); NCall 285 ra 2 1;
   NReturn 287] []; NPlain 289 (QGet 1)].

(* ── the numbers it decides by ── *)

(* The memory after the node's height is written. *)
Definition bal_m1 (m : Z -> Z) (t x : Z) : Z -> Z := mstore m 4 (u32 (slot t x) + 48) (height_of m t x).

(* The left child's height less the right child's, as 32 bits hold it. *)
Definition bal_of (m : Z -> Z) (t x : Z) : Z := (u32 (hgt3 m t x) - u32 (hgt4 m t x)) mod M32.

(* Higher on the left by more than one; on the right. *)
Definition heavy_l (m : Z -> Z) (t x : Z) : bool := s32 1 <? s32 (bal_of (bal_m1 m t x) t x).
Definition heavy_r (m : Z -> Z) (t x : Z) : bool := s32 (bal_of (bal_m1 m t x) t x) <? s32 4294967295.

(* The node's child at `off`. *)
Definition kid (off : Z) (m : Z -> Z) (t x : Z) : Z := word (bal_m1 m t x) (u32 (slot t x) + off).

(* The left child leans right; the right child leans left. *)
Definition lean_l (m : Z -> Z) (t x : Z) : bool :=
  u32 (hgt3 (bal_m1 m t x) t (kid 40 m t x)) <? u32 (hgt4 (bal_m1 m t x) t (kid 40 m t x)).
Definition lean_r (m : Z -> Z) (t x : Z) : bool :=
  u32 (hgt4 (bal_m1 m t x) t (kid 44 m t x)) <? u32 (hgt3 (bal_m1 m t x) t (kid 44 m t x)).

Section Bal.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* One side's turn: the first call (at byte `q1`, when the child at `off`
   leans the other way) on the table and that child, its answer stored in the
   node's field `off`; the second (at `q2`) on the table and the node, whose
   answer is returned. `q3` and `q4` are the other side's two calls. *)
Definition turn (lean : bool) (off : Z) (q1 q2 q3 q4 : nat) (loc mem glo : Z -> Z) (ev : nat)
    (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  if lean then
    o = ORet s' /\ cstk s' = [oval O (S ev) 0%nat] /\ cmem s' = omem O (S ev) /\ cglo s' = oglo O (S ev)
    /\ cev s' = S (S ev)
    /\ map cstk (calls_at tr q1) = [[kid off mem t x; t; slot t x]]
    /\ map cmem (calls_at tr q1) = [bal_m1 mem t x]
    /\ map cglo (calls_at tr q1) = [glo]
    /\ map cev (calls_at tr q1) = [ev]
    /\ map cstk (calls_at tr q2) = [[x; t]]
    /\ map cmem (calls_at tr q2) = [mstore (omem O ev) 4 (u32 (slot t x) + off) (oval O ev 0%nat)]
    /\ map cglo (calls_at tr q2) = [oglo O ev]
    /\ map cev (calls_at tr q2) = [S ev]
    /\ calls_at tr q3 = [] /\ calls_at tr q4 = []
  else
    o = ORet s' /\ cstk s' = [oval O ev 0%nat] /\ cmem s' = omem O ev /\ cglo s' = oglo O ev /\ cev s' = S ev
    /\ map cstk (calls_at tr q2) = [[x; t]]
    /\ map cmem (calls_at tr q2) = [bal_m1 mem t x]
    /\ map cglo (calls_at tr q2) = [glo]
    /\ map cev (calls_at tr q2) = [ev]
    /\ calls_at tr q1 = [] /\ calls_at tr q3 = [] /\ calls_at tr q4 = [].

Definition bal_post (st : list Z) (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  if heavy_l mem t x then turn (lean_l mem t x) 40 186 196 275 285 loc mem glo ev tr o s'
  else if heavy_r mem t x then turn (lean_r mem t x) 44 275 285 186 196 loc mem glo ev tr o s'
  else
    o = ONext s' /\ cstk s' = x :: st /\ cmem s' = bal_m1 mem t x /\ cglo s' = glo /\ cev s' = ev
    /\ calls_at tr 186 = [] /\ calls_at tr 196 = [] /\ calls_at tr 275 = [] /\ calls_at tr 285 = [].

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 bal_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    bal_post turn bal_m1 bal_of heavy_l heavy_r kid lean_l lean_r height_of hgt3 hgt4 taller word slot slot'].

Ltac nf c :=
  eval cbv beta iota zeta delta [evals eval1 bal_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    bal_post turn bal_m1 bal_of heavy_l heavy_r kid lean_l lean_r height_of hgt3 hgt4 taller word slot slot'] in c.

(* Decide the test the evaluation has come to, which must be `c`. *)
Ltac split_on c :=
  let c' := nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:?
  end;
  [change (is0 1) with false | change (is0 0) with true]; ev_norm.

Ltac leaf :=
  let Ev := fresh "Ev" in
  intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- <-];
  match goal with H : outst _ _ |- _ => cbn [outst] in H; subst end;
  ev_norm; repeat split.

Theorem bal_ends : forall ra rb f s tr o,
  run uo bo O f (bal_tree ra rb) s = (tr, o) ->
  forall s', outst o s' -> bal_post (cstk s) (cloc s) (cmem s) (cglo s) (cev s) tr o s'.
Proof.
  intros ra rb f [loc stk mem glo ev] tr o E s' Hs'.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (bal_tree ra rb) _ tr o (eq_refl : loopfree (bal_tree ra rb) = true) E Ho) as Ev.
  clear E Ho.
  cbn [cstk cloc cmem cglo cev]. revert Ev. ev_norm.
  split_on (heavy_l mem (loc 0) (loc 1)).
  - split_on (lean_l mem (loc 0) (loc 1)); leaf.
  - split_on (heavy_r mem (loc 0) (loc 1)).
    + split_on (lean_r mem (loc 0) (loc 1)); leaf.
    + leaf.
Qed.

(* With more fuel than the 159 its tree weighs, a run ends in a state: at its
   end, or in one of its two returns. *)
Theorem bal_halts : forall ra rb s,
  forall f, (159 < f)%nat ->
  exists tr s', run uo bo O f (bal_tree ra rb) s = (tr, ONext s')
                \/ run uo bo O f (bal_tree ra rb) s = (tr, ORet s').
Proof.
  intros ra rb [loc stk mem glo ev] f Hf.
  rewrite (evals_run uo bo O f (bal_tree ra rb) _ (eq_refl : loopfree (bal_tree ra rb) = true) Hf).
  ev_norm.
  split_on (heavy_l mem (loc 0) (loc 1)).
  - split_on (lean_l mem (loc 0) (loc 1)); eexists; eexists; right; reflexivity.
  - split_on (heavy_r mem (loc 0) (loc 1)).
    + split_on (lean_r mem (loc 0) (loc 1)); eexists; eexists; right; reflexivity.
    + eexists; eexists; left; reflexivity.
Qed.

End Bal.

Print Assumptions bal_ends.
Print Assumptions bal_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, and the two functions it calls
   ARE the two rotations GuardPartRot.v's theorems are about: `ra` the one
   that brings up the child at +44, `rb` the one that brings up the child at
   +40. *)
Definition module_bals (wasm : list Z) (f ra rb : Z) : Prop :=
  (exists rho, module_tree wasm f = Some (repos rho (bal_tree ra rb)))
  /\ module_rots wasm ra 44 /\ module_rots wasm rb 40.

Theorem module_bal_ends : forall wasm f ra rb,
  module_bals wasm f ra rb ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' ->
       exists rho tr0, tr = map (rl rho) tr0
                       /\ bal_post O (cstk s) (cloc s) (cmem s) (cglo s) (cev s) tr0 o s')
    /\ ((159 < fuel)%nat ->
        exists tr s', run uo bo O fuel tree s = (tr, ONext s') \/ run uo bo O fuel tree s = (tr, ORet s')).
Proof.
  intros wasm f ra rb [(rho & Ht) _] tree Ht' uo bo O fuel s.
  assert (Et : tree = repos rho (bal_tree ra rb)) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - intros tr o E s' Hs'. rewrite run_repos in E.
    destruct (run uo bo O fuel (bal_tree ra rb) s) as [tr0 o0] eqn:E0. injection E as <- <-.
    exists rho, tr0. split; [reflexivity | exact (bal_ends uo bo O ra rb fuel s tr0 o0 E0 s' Hs')].
  - intros Hf. rewrite run_repos.
    destruct (bal_halts uo bo O ra rb s fuel Hf) as (tr0 & s0 & [E | E]); rewrite E; cbv beta iota;
      eexists; eexists; [left | right]; reflexivity.
Qed.

(* Which of the listed functions of a module are the routine, each with the
   two functions it is to call: the module's trees are made once; the
   function's is compared with `bal_tree` of the two, and the two functions'
   with the two rotations' trees. *)
Definition bals_all (wasm : list Z) (fs : list (Z * Z * Z)) : list (Z * Z * Z * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => (fst (fst c), snd (fst c), snd c,
                 same_upto MT (bal_tree (snd (fst c)) (snd c)) (fst (fst c))
                 && same (rot_tree 44 40) (snd (fst c)) && same (rot_tree 40 44) (snd c))) fs.

(* A function the list names: its index is not negative (a direct call's
   index), and the tree the kernel reads for it is the one compared with. *)
Lemma tab_at : forall wasm g t0,
  (0 <=? g) && match tab (module_trees wasm) g with Some t => tree_eqb t t0 | None => false end = true ->
  0 <= g /\ tab (module_trees wasm) g = Some t0.
Proof.
  intros wasm g t0 H. apply andb_true_iff in H. destruct H as [H0 H]. apply Z.leb_le in H0.
  split; [exact H0 |].
  destruct (tab (module_trees wasm) g) as [t|] eqn:Et; [| discriminate H].
  apply tree_eqb_eq in H. subst t. reflexivity.
Qed.

Lemma tab_is : forall wasm g t0,
  (0 <=? g) && match tab (module_trees wasm) g with Some t => tree_eqb t t0 | None => false end = true ->
  module_tree wasm g = Some t0.
Proof.
  intros wasm g t0 H. destruct (tab_at wasm g t0 H) as [_ Et].
  exact (module_trees_sound wasm g _ (tab_in (module_trees wasm) g _ Et)).
Qed.

Theorem bals_all_sound : forall wasm fs f ra rb,
  In (f, ra, rb, true) (bals_all wasm fs) -> module_bals wasm f ra rb.
Proof.
  intros wasm fs f ra rb H. unfold bals_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[f' ra'] rb'] & E & _). cbn [fst snd] in E. injection E as -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (same_upto_is wasm _ f E1) |]. split.
  - split; [left; reflexivity | exact (tab_is wasm ra _ E2)].
  - split; [right; reflexivity | exact (tab_is wasm rb _ E3)].
Qed.

Print Assumptions module_bal_ends.
Print Assumptions bals_all_sound.
