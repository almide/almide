(* Almide trust spine — the routine that puts an entry's key in a keyed
   table, growing the table's tree when it is full, as it ships.

   Called with the table `t` (its tree's root at +24, how many nodes it has
   at +28 and room for at +32, its nodes from +36), where the keys are (a
   block, a stride and an offset) and the entry's number:

     the nodes are full   it asks the allocator for a block of twice the
                          room, copies the table there, writes the new room,
                          gives up `t`, and goes on with the new block;
     then                 it reads the entry's key and calls the insert
                          routine on (table, root, the keys' place, the
                          entry, the key), stores what that returns as the
                          root, and returns the table.

   `mset_tree al dc ins` is its 64 instructions, with the three functions it
   calls. It holds no loop: what every run does is what GuardPartEval.v's
   `evals` computes of it.

     mset_ends    of every run from an empty stack that ends in a state: the
                  state, and exactly which calls were made -- at each the
                  values handed, the memory and the count of calls there.
     mset_halts   with more fuel than it has instructions, the run ends in a
                  state.

   NOT SAID: what the three functions do (a call returns anything and leaves
   any memory); that `t` is a table. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos
  GuardPartBal GuardPartIns.
Import ListNotations.
Open Scope Z_scope.

Definition mset_tree (al dc ins : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 28); NPlain 5 (QGet 0); NPlain 7 (QLoad 40 32); NPlain 10 (QBin
   79); NIf 11 false false [NPlain 13 (QGet 0); NPlain 15 (QLoad 40 32); NPlain 18 (QSet 5); NPlain 20
   (QConst 24); NPlain 22 (QGet 5); NPlain 24 (QConst 1); NPlain 26 (QBin 116); NPlain 27 (QConst 1);
   NPlain 29 (QBin 106); NPlain 30 (QConst 4); NPlain 32 (QBin 116); NPlain 33 (QBin 106); NCall 34 al 1
   1; NPlain 36 (QSet 6); NPlain 38 (QGet 6); NPlain 40 (QConst 12); NPlain 42 (QBin 106); NPlain 43
   (QGet 0); NPlain 45 (QConst 12); NPlain 47 (QBin 106); NPlain 48 (QConst 24); NPlain 50 (QGet 5);
   NPlain 52 (QConst 1); NPlain 54 (QBin 106); NPlain 55 (QConst 4); NPlain 57 (QBin 116); NPlain 58
   (QBin 106); NPlain 59 QCopy; NPlain 63 (QGet 6); NPlain 65 (QGet 5); NPlain 67 (QConst 1); NPlain 69
   (QBin 116); NPlain 70 (QStore 54 32); NPlain 73 (QGet 0); NCall 75 dc 1 0; NPlain 77 (QGet 6); NPlain
   79 (QSet 0)] []; NPlain 82 (QGet 1); NPlain 84 (QConst 12); NPlain 86 (QBin 106); NPlain 87 (QGet 4);
   NPlain 89 (QConst 1); NPlain 91 (QBin 107); NPlain 92 (QGet 2); NPlain 94 (QBin 108); NPlain 95 (QBin
   106); NPlain 96 (QGet 3); NPlain 98 (QBin 106); NPlain 99 (QLoad 40 0); NPlain 102 (QSet 7); NPlain
   104 (QGet 0); NPlain 106 (QGet 0); NPlain 108 (QGet 0); NPlain 110 (QLoad 40 24); NPlain 113 (QGet
   1); NPlain 115 (QGet 2); NPlain 117 (QGet 3); NPlain 119 (QGet 4); NPlain 121 (QGet 7); NCall 123 ins
   7 1; NPlain 125 (QStore 54 24); NPlain 128 (QGet 0)].

(* ── the numbers ── *)

Definition ms_count (m : Z -> Z) (t : Z) : Z := word m (u32 t + 28).
Definition ms_cap (m : Z -> Z) (t : Z) : Z := word m (u32 t + 32).

(* There is room for one more node. *)
Definition ms_room (m : Z -> Z) (t : Z) : bool := u32 (ms_count m t) <? u32 (ms_cap m t).

(* The size asked for: the 24 bytes before the nodes, and sixteen for each
   of twice the room and one. What is copied: those 24, and the room's nodes
   and one. *)
Definition ms_size (m : Z -> Z) (t : Z) : Z := add32 24 (shl32 (add32 (shl32 (ms_cap m t) 1) 1) 4).
Definition ms_copied (m : Z -> Z) (t : Z) : Z := add32 24 (shl32 (add32 (ms_cap m t) 1) 4).

(* The table copied to the block at `r`, with its new room written. *)
Definition ms_grown (M m : Z -> Z) (t r : Z) : Z -> Z :=
  mstore (mcopy M (u32 (add32 r 12)) (u32 (add32 t 12)) (u32 (ms_copied m t))) 4 (u32 r + 32) (shl32 (ms_cap m t) 1).

(* The entry's key: the word at the keys' block, twelve past its address,
   `stride` times the entry's number less one, and `off`. *)
Definition ms_key (M : Z -> Z) (keys stride off e : Z) : Z :=
  word M (u32 (add32 (add32 (add32 keys 12) (mul32 (sub32 e 1) stride)) off) + 0).

Section MSet.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The call of the insert routine, the `k`-th call, in the memory `M`, on
   the table at `T`; its answer stored as the root; `T` returned. *)
Definition ms_tail (T : Z) (M : Z -> Z) (k : nat) (loc : Z -> Z) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  map cstk (calls_at tr 123)
  = [[ms_key M (loc 1) (loc 2) (loc 3) (loc 4); loc 4; loc 3; loc 2; loc 1; word M (u32 T + 24); T; T]]
  /\ map cmem (calls_at tr 123) = [M]
  /\ map cev (calls_at tr 123) = [k]
  /\ o = ONext s' /\ cstk s' = [T] /\ cmem s' = mstore (omem O k) 4 (u32 T + 24) (oval O k 0%nat)
  /\ cglo s' = oglo O k /\ cev s' = S k.

Definition mset_post (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let t := loc 0 in
  if ms_room mem t then
    calls_at tr 34 = [] /\ calls_at tr 75 = [] /\ ms_tail t mem ev loc tr o s'
  else
    let r := oval O ev 0%nat in
    map cstk (calls_at tr 34) = [[ms_size mem t]]
    /\ map cmem (calls_at tr 34) = [mem] /\ map cev (calls_at tr 34) = [ev]
    /\ map cstk (calls_at tr 75) = [[t]]
    /\ map cmem (calls_at tr 75) = [ms_grown (omem O ev) mem t r]
    /\ map cev (calls_at tr 75) = [S ev]
    /\ ms_tail r (omem O (S ev)) (S (S ev)) loc tr o s'.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word].

Ltac nf c :=
  eval cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word] in c.

Ltac split_no c :=
  let c' := nf c in
  match goal with
  | |- context [is0 (if c' then 0 else 1)] => destruct c' eqn:?
  end;
  [change (is0 0) with true | change (is0 1) with false]; ev_norm.

Ltac leaf :=
  let Ev := fresh "Ev" in
  intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- <-];
  match goal with H : outst _ _ |- _ => cbn [outst] in H; subst end;
  ev_norm; repeat split.

Theorem mset_ends : forall al dc ins f s tr o,
  run uo bo O f (mset_tree al dc ins) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' -> mset_post (cloc s) (cmem s) (cglo s) (cev s) tr o s'.
Proof.
  intros al dc ins f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk] in Hs. subst stk.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (mset_tree al dc ins) _ tr o
                (eq_refl : loopfree (mset_tree al dc ins) = true) E Ho) as Ev.
  clear E Ho. cbn [cloc cmem cglo cev]. revert Ev. ev_norm.
  split_no (ms_room mem (loc 0)); leaf.
Qed.

(* With more fuel than its 68 instructions, a run from an empty stack ends in
   a state, at its end. *)
Theorem mset_halts : forall al dc ins s, cstk s = [] ->
  forall f, (68 < f)%nat -> exists tr s', run uo bo O f (mset_tree al dc ins) s = (tr, ONext s').
Proof.
  intros al dc ins [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  rewrite (evals_run uo bo O f (mset_tree al dc ins) _ (eq_refl : loopfree (mset_tree al dc ins) = true) Hf).
  ev_norm.
  split_no (ms_room mem (loc 0)); eexists; eexists; reflexivity.
Qed.

End MSet.

Print Assumptions mset_ends.
Print Assumptions mset_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, and the function it calls last
   IS the insert routine of GuardPartIns.v (with its comparison, its
   balancing routine, and that routine's two rotations). *)
Definition module_msets (wasm : list Z) (f al dc ins cmp bal ra rb : Z) : Prop :=
  (exists rho, module_tree wasm f = Some (repos rho (mset_tree al dc ins))) /\ module_inss wasm ins cmp bal ra rb.

Theorem module_mset_ends : forall wasm f al dc ins cmp bal ra rb,
  module_msets wasm f al dc ins cmp bal ra rb ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' ->
       exists rho tr0, tr = map (rl rho) tr0 /\ mset_post O (cloc s) (cmem s) (cglo s) (cev s) tr0 o s')
    /\ ((68 < fuel)%nat -> exists tr s', run uo bo O fuel tree s = (tr, ONext s')).
Proof.
  intros wasm f al dc ins cmp bal ra rb [(rho & Ht) _] tree Ht' uo bo O fuel s Hs.
  assert (Et : tree = repos rho (mset_tree al dc ins)) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - intros tr o E s' Hs'. rewrite run_repos in E.
    destruct (run uo bo O fuel (mset_tree al dc ins) s) as [tr0 o0] eqn:E0. injection E as <- <-.
    exists rho, tr0. split; [reflexivity | exact (mset_ends uo bo O al dc ins fuel s tr0 o0 E0 Hs s' Hs')].
  - intros Hf. rewrite run_repos.
    destruct (mset_halts uo bo O al dc ins s Hs fuel Hf) as (tr0 & s0 & E). rewrite E. cbv beta iota.
    eexists. eexists. reflexivity.
Qed.

(* A candidate: the function; the allocator, the routine that gives a block
   up and the insert routine it calls; and the insert routine's comparison,
   balancing routine and two rotations. *)
Definition mcand : Type := (Z * Z * Z * Z * Z * Z * Z * Z)%type.

Definition msets_all (wasm : list Z) (cs : list mcand) : list (mcand * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) =>
                    (c, same_upto MT (mset_tree al dc ins) f && same_upto MT (ins_tree cmp ins bal) ins
                        && same_upto MT (bal_tree ra rb) bal
                        && same (rot_tree 44 40) ra && same (rot_tree 40 44) rb)
                end) cs.

Theorem msets_all_sound : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_all wasm cs) -> module_msets wasm f al dc ins cmp bal ra rb.
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H. unfold msets_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (same_upto_is wasm _ f E1) |]. split; [exact (same_upto_is wasm _ ins E2) |].
  split; [exact (same_upto_is wasm _ bal E3) |]. split.
  - split; [left; reflexivity | exact (tab_is wasm ra _ E4)].
  - split; [right; reflexivity | exact (tab_is wasm rb _ E5)].
Qed.

Print Assumptions module_mset_ends.
Print Assumptions msets_all_sound.
