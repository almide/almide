(* Almide trust spine — the routine that puts a key in the keyed table's
   tree, as it ships.

   Called with the table `t`, a node's slot `x`, where the keys are (a block,
   a stride and an offset), the entry's number and the key:

     x is 0     it takes the next slot of the table (the count at +28, one
                more), writes there the entry's number, no children and the
                height 1, and returns that slot;
     else       it calls the comparison with the key and the key the node's
                entry holds; below zero, it calls ITSELF on the node's left
                child and stores what that returns in the node's left field;
                otherwise the same on the right; then it returns what the
                balancing routine returns on (t, x).

   `ins_tree cmp self bal` is its 104 instructions, with the three functions
   it calls. It holds no loop (it calls itself: on the reference run a call
   is answered, not followed), so what every run does is what
   GuardPartEval.v's `evals` computes of it:

     ins_ends    of every run that ends in a state, from whatever stack: the
                 state, and exactly which calls were made -- at each the
                 values handed, the memory and the count of calls there.
     ins_halts   with more fuel than it has instructions, the run ends in a
                 state.

   NOT SAID: what the three functions do (a call returns anything and leaves
   any memory): so nothing about the tree after the whole insertion, and
   nothing about how deep it calls itself. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos
  GuardPartBal.
Import ListNotations.
Open Scope Z_scope.

Definition ins_tree (cmp self bal : Z) : list node :=
  [NPlain 0 (QGet 1); NPlain 2 (QUn 69); NIf 3 false false [NPlain 5 (QGet 0); NPlain 7 (QLoad 40 28);
   NPlain 10 (QConst 1); NPlain 12 (QBin 106); NPlain 13 (QSet 7); NPlain 15 (QGet 0); NPlain 17 (QGet
   7); NPlain 19 (QStore 54 28); NPlain 22 (QGet 0); NPlain 24 (QGet 7); NPlain 26 (QConst 4); NPlain 28
   (QBin 116); NPlain 29 (QBin 106); NPlain 30 (QGet 5); NPlain 32 (QStore 54 36); NPlain 35 (QGet 0);
   NPlain 37 (QGet 7); NPlain 39 (QConst 4); NPlain 41 (QBin 116); NPlain 42 (QBin 106); NPlain 43
   (QConst 0); NPlain 45 (QStore 54 40); NPlain 48 (QGet 0); NPlain 50 (QGet 7); NPlain 52 (QConst 4);
   NPlain 54 (QBin 116); NPlain 55 (QBin 106); NPlain 56 (QConst 0); NPlain 58 (QStore 54 44); NPlain 61
   (QGet 0); NPlain 63 (QGet 7); NPlain 65 (QConst 4); NPlain 67 (QBin 116); NPlain 68 (QBin 106);
   NPlain 69 (QConst 1); NPlain 71 (QStore 54 48); NPlain 74 (QGet 7); NReturn 76] []; NPlain 78 (QGet
   6); NPlain 80 (QGet 2); NPlain 82 (QConst 12); NPlain 84 (QBin 106); NPlain 85 (QGet 0); NPlain 87
   (QGet 1); NPlain 89 (QConst 4); NPlain 91 (QBin 116); NPlain 92 (QBin 106); NPlain 93 (QLoad 40 36);
   NPlain 96 (QConst 1); NPlain 98 (QBin 107); NPlain 99 (QGet 3); NPlain 101 (QBin 108); NPlain 102
   (QBin 106); NPlain 103 (QGet 4); NPlain 105 (QBin 106); NPlain 106 (QLoad 40 0); NCall 109 cmp 2 1;
   NPlain 111 (QConst 0); NPlain 113 (QBin 72); NIf 114 false true [NPlain 116 (QGet 0); NPlain 118
   (QGet 1); NPlain 120 (QConst 4); NPlain 122 (QBin 116); NPlain 123 (QBin 106); NPlain 124 (QGet 0);
   NPlain 126 (QGet 0); NPlain 128 (QGet 1); NPlain 130 (QConst 4); NPlain 132 (QBin 116); NPlain 133
   (QBin 106); NPlain 134 (QLoad 40 40); NPlain 137 (QGet 2); NPlain 139 (QGet 3); NPlain 141 (QGet 4);
   NPlain 143 (QGet 5); NPlain 145 (QGet 6); NCall 147 self 7 1; NPlain 149 (QStore 54 40)] [NPlain 153
   (QGet 0); NPlain 155 (QGet 1); NPlain 157 (QConst 4); NPlain 159 (QBin 116); NPlain 160 (QBin 106);
   NPlain 161 (QGet 0); NPlain 163 (QGet 0); NPlain 165 (QGet 1); NPlain 167 (QConst 4); NPlain 169
   (QBin 116); NPlain 170 (QBin 106); NPlain 171 (QLoad 40 44); NPlain 174 (QGet 2); NPlain 176 (QGet
   3); NPlain 178 (QGet 4); NPlain 180 (QGet 5); NPlain 182 (QGet 6); NCall 184 self 7 1; NPlain 186
   (QStore 54 44)]; NPlain 190 (QGet 0); NPlain 192 (QGet 1); NCall 194 bal 2 1].

(* ── the numbers ── *)

(* The slot a new node takes: the table's count, one more. *)
Definition ins_n (m : Z -> Z) (t : Z) : Z := (u32 (word m (u32 t + 28)) + u32 1) mod M32.

(* The memory with the new node: the count, the entry's number, no children,
   the height 1. *)
Definition ins_leaf (m : Z -> Z) (t e : Z) : Z -> Z :=
  let n := ins_n m t in
  mstore (mstore (mstore (mstore (mstore m 4 (u32 t + 28) n)
    4 (u32 (slot t n) + 36) e) 4 (u32 (slot t n) + 40) 0) 4 (u32 (slot t n) + 44) 0) 4 (u32 (slot t n) + 48) 1.

(* The key the node's entry holds: the word at the keys' block, twelve past
   its address, `stride` times the entry's number less one, and `off`. *)
Definition ins_key (m : Z -> Z) (t x keys stride off : Z) : Z :=
  word m (u32 ((u32 ((u32 ((u32 keys + u32 12) mod M32)
                      + u32 ((u32 ((u32 (word m (u32 (slot t x) + 36)) - u32 1) mod M32) * u32 stride) mod M32))
                     mod M32) + u32 off) mod M32) + 0).

Section Ins.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* One side: the call of itself at byte `q` (the other side's is at `q'`) on
   the node's child at `fld`, its answer stored in that field; then the
   balancing routine on the node. *)
Definition ins_side (st : list Z) (fld : Z) (q q' : nat) (loc : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  map cstk (calls_at tr q)
  = [[loc 6; loc 5; loc 4; loc 3; loc 2; word (omem O ev) (u32 (slot t x) + fld); t; slot t x]]
  /\ map cmem (calls_at tr q) = [omem O ev]
  /\ map cev (calls_at tr q) = [S ev]
  /\ calls_at tr q' = []
  /\ map cstk (calls_at tr 194) = [x :: t :: st]
  /\ map cmem (calls_at tr 194) = [mstore (omem O (S ev)) 4 (u32 (slot t x) + fld) (oval O (S ev) 0%nat)]
  /\ map cev (calls_at tr 194) = [S (S ev)]
  /\ o = ONext s' /\ cstk s' = oval O (S (S ev)) 0%nat :: st /\ cmem s' = omem O (S (S ev))
  /\ cglo s' = oglo O (S (S ev)) /\ cev s' = S (S (S ev)).

Definition ins_post (st : list Z) (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  let x := loc 1 in
  if u32 x =? 0 then
    o = ORet s' /\ cstk s' = [ins_n mem t] /\ cmem s' = ins_leaf mem t (loc 5) /\ cglo s' = glo /\ cev s' = ev
    /\ calls_at tr 109 = [] /\ calls_at tr 147 = [] /\ calls_at tr 184 = [] /\ calls_at tr 194 = []
  else
    map cstk (calls_at tr 109) = [ins_key mem t x (loc 2) (loc 3) (loc 4) :: loc 6 :: st]
    /\ map cmem (calls_at tr 109) = [mem]
    /\ map cev (calls_at tr 109) = [ev]
    /\ (if s32 (oval O ev 0%nat) <? s32 0
        then ins_side st 40 147 184 loc ev tr o s'
        else ins_side st 44 184 147 loc ev tr o s').

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 ins_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    ins_post ins_side ins_n ins_leaf ins_key word slot].

Ltac nf c :=
  eval cbv beta iota zeta delta [evals eval1 ins_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    ins_post ins_side ins_n ins_leaf ins_key word slot] in c.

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

Theorem ins_ends : forall cmp self bal f s tr o,
  run uo bo O f (ins_tree cmp self bal) s = (tr, o) ->
  forall s', outst o s' -> ins_post (cstk s) (cloc s) (cmem s) (cglo s) (cev s) tr o s'.
Proof.
  intros cmp self bal f [loc stk mem glo ev] tr o E s' Hs'.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (ins_tree cmp self bal) _ tr o
                (eq_refl : loopfree (ins_tree cmp self bal) = true) E Ho) as Ev.
  clear E Ho. cbn [cstk cloc cmem cglo cev]. revert Ev. ev_norm.
  split_on (u32 (loc 1) =? 0).
  - leaf.
  - split_on (s32 (oval O ev 0%nat) <? s32 0); leaf.
Qed.

(* With more fuel than the 104 its tree weighs, a run ends in a state: at its
   end, or in its return. *)
Theorem ins_halts : forall cmp self bal s,
  forall f, (104 < f)%nat ->
  exists tr s', run uo bo O f (ins_tree cmp self bal) s = (tr, ONext s')
                \/ run uo bo O f (ins_tree cmp self bal) s = (tr, ORet s').
Proof.
  intros cmp self bal [loc stk mem glo ev] f Hf.
  rewrite (evals_run uo bo O f (ins_tree cmp self bal) _ (eq_refl : loopfree (ins_tree cmp self bal) = true) Hf).
  ev_norm.
  split_on (u32 (loc 1) =? 0).
  - eexists; eexists; right; reflexivity.
  - split_on (s32 (oval O ev 0%nat) <? s32 0); eexists; eexists; left; reflexivity.
Qed.

End Ins.

Print Assumptions ins_ends.
Print Assumptions ins_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine: the function it calls on a
   child is `f` itself, and the one it calls last IS the balancing routine
   of GuardPartBal.v (whose two are the rotations of GuardPartRot.v). *)
Definition module_inss (wasm : list Z) (f cmp bal ra rb : Z) : Prop :=
  (exists rho, module_tree wasm f = Some (repos rho (ins_tree cmp f bal))) /\ module_bals wasm bal ra rb.

Theorem module_ins_ends : forall wasm f cmp bal ra rb,
  module_inss wasm f cmp bal ra rb ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' ->
       exists rho tr0, tr = map (rl rho) tr0
                       /\ ins_post O (cstk s) (cloc s) (cmem s) (cglo s) (cev s) tr0 o s')
    /\ ((104 < fuel)%nat ->
        exists tr s', run uo bo O fuel tree s = (tr, ONext s') \/ run uo bo O fuel tree s = (tr, ORet s')).
Proof.
  intros wasm f cmp bal ra rb [(rho & Ht) _] tree Ht' uo bo O fuel s.
  assert (Et : tree = repos rho (ins_tree cmp f bal)) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - intros tr o E s' Hs'. rewrite run_repos in E.
    destruct (run uo bo O fuel (ins_tree cmp f bal) s) as [tr0 o0] eqn:E0. injection E as <- <-.
    exists rho, tr0. split; [reflexivity | exact (ins_ends uo bo O cmp f bal fuel s tr0 o0 E0 s' Hs')].
  - intros Hf. rewrite run_repos.
    destruct (ins_halts uo bo O cmp f bal s fuel Hf) as (tr0 & s0 & [E | E]); rewrite E; cbv beta iota;
      eexists; eexists; [left | right]; reflexivity.
Qed.

(* A candidate: the function, the comparison it calls, the balancing routine,
   and that routine's two rotations. *)
Definition icand : Type := (Z * Z * Z * Z * Z)%type.

Definition inss_all (wasm : list Z) (cs : list icand) : list (icand * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, cmp, bal, ra, rb) =>
                    (c, same_upto MT (ins_tree cmp f bal) f && same_upto MT (bal_tree ra rb) bal
                        && same (rot_tree 44 40) ra && same (rot_tree 40 44) rb)
                end) cs.

Theorem inss_all_sound : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_all wasm cs) -> module_inss wasm f cmp bal ra rb.
Proof.
  intros wasm cs f cmp bal ra rb H. unfold inss_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (same_upto_is wasm _ f E1) |]. split; [exact (same_upto_is wasm _ bal E2) |]. split.
  - split; [left; reflexivity | exact (tab_is wasm ra _ E3)].
  - split; [right; reflexivity | exact (tab_is wasm rb _ E4)].
Qed.

Print Assumptions module_ins_ends.
Print Assumptions inss_all_sound.
