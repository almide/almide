(* Almide trust spine — the routine that adds an eight-byte value to a list,
   as it ships.

   Called with a list's block `l` (its length in bytes at +4, its capacity at
   +8, its elements from +12) and a 64-bit value:

     eight bytes of room   it stores the value past the last element, makes
                           the length eight more, and returns `l`;
     no room               it asks the allocator for a block of twice the
                           capacity (at least 32; all ones when the capacity
                           has its top bit), has the copying routine copy
                           the elements there, stores the value and the new
                           length in the new block, gives up `l`, and
                           returns the new block.

   `push8_tree al cp dc` is its 59 instructions, with the three functions it
   calls. It holds no loop: what every run does is what GuardPartEval.v's
   `evals` computes of it.

     push8_ends   of every run from an empty stack that ends in a state: the
                  state, and exactly which calls were made -- at each the
                  values handed, the memory and the count of calls there.
     push8_halts  with more fuel than it has instructions, the run ends in a
                  state.

   NOT SAID: what the three functions do (a call returns anything and leaves
   any memory); that `l` is a list. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal.
Import ListNotations.
Open Scope Z_scope.

Definition push8_tree (al cp dc : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 4); NPlain 5 (QSet 2); NPlain 7 (QGet 0); NPlain 9 (QLoad 40
   8); NPlain 12 (QSet 3); NPlain 14 (QGet 3); NPlain 16 (QGet 2); NPlain 18 (QBin 107); NPlain 19
   (QConst 8); NPlain 21 (QBin 79); NIf 22 false false [NPlain 24 (QGet 0); NPlain 26 (QGet 2); NPlain
   28 (QBin 106); NPlain 29 (QGet 1); NPlain 31 (QStore 55 12); NPlain 34 (QGet 0); NPlain 36 (QGet 2);
   NPlain 38 (QConst 8); NPlain 40 (QBin 106); NPlain 41 (QStore 54 4); NPlain 44 (QGet 0); NReturn 46]
   []; NPlain 48 (QConst 4294967295); NPlain 50 (QGet 3); NPlain 52 (QConst 1); NPlain 54 (QBin 116);
   NPlain 55 (QGet 3); NPlain 57 (QConst 0); NPlain 59 (QBin 72); NPlain 60 QSelect; NPlain 61 (QSet 3);
   NPlain 63 (QGet 3); NPlain 65 (QConst 32); NPlain 67 (QBin 73); NIf 68 false false [NPlain 70 (QConst
   32); NPlain 72 (QSet 3)] []; NPlain 75 (QGet 3); NCall 77 al 1 1; NPlain 79 (QSet 4); NPlain 81 (QGet
   4); NPlain 83 (QConst 12); NPlain 85 (QBin 106); NPlain 86 (QGet 0); NPlain 88 (QConst 12); NPlain 90
   (QBin 106); NPlain 91 (QGet 2); NCall 93 cp 3 0; NPlain 95 (QGet 4); NPlain 97 (QGet 2); NPlain 99
   (QBin 106); NPlain 100 (QGet 1); NPlain 102 (QStore 55 12); NPlain 105 (QGet 4); NPlain 107 (QGet 2);
   NPlain 109 (QConst 8); NPlain 111 (QBin 106); NPlain 112 (QStore 54 4); NPlain 115 (QGet 0); NCall
   117 dc 1 0; NPlain 119 (QGet 4)].

(* ── the numbers ── *)

Definition p8_len (m : Z -> Z) (l : Z) : Z := word m (u32 l + 4).
Definition p8_cap (m : Z -> Z) (l : Z) : Z := word m (u32 l + 8).

(* Fewer than eight bytes are left. *)
Definition p8_full (m : Z -> Z) (l : Z) : bool := u32 (sub32 (p8_cap m l) (p8_len m l)) <? u32 8.

(* The value and the new length, in the block at `b` that holds `len` bytes. *)
Definition p8_put (m : Z -> Z) (b len v : Z) : Z -> Z :=
  mstore (mstore m 8 (u32 (add32 b len) + 12) v) 4 (u32 b + 4) (add32 len 8).

(* Twice the capacity; all ones when its top bit is set. *)
Definition p8_twice (m : Z -> Z) (l : Z) : Z :=
  if u32 (if s32 (p8_cap m l) <? s32 0 then 1 else 0) =? 0 then shl32 (p8_cap m l) 1 else 4294967295.
Definition p8_small (m : Z -> Z) (l : Z) : bool := u32 (p8_twice m l) <? u32 32.
Definition p8_newcap (m : Z -> Z) (l : Z) : Z := if p8_small m l then 32 else p8_twice m l.

Section Push8.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition push8_post (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) (s' : cst) : Prop :=
  let l := loc 0 in
  let v := loc 1 in
  let len := p8_len mem l in
  if p8_full mem l then
    let r := oval O ev 0%nat in
    map cstk (calls_at tr 77) = [[p8_newcap mem l]]
    /\ map cmem (calls_at tr 77) = [mem] /\ map cev (calls_at tr 77) = [ev]
    /\ map cstk (calls_at tr 93) = [[len; add32 l 12; add32 r 12]]
    /\ map cmem (calls_at tr 93) = [omem O ev] /\ map cev (calls_at tr 93) = [S ev]
    /\ map cstk (calls_at tr 117) = [[l]]
    /\ map cmem (calls_at tr 117) = [p8_put (omem O (S ev)) r len v] /\ map cev (calls_at tr 117) = [S (S ev)]
    /\ o = ONext s' /\ cstk s' = [r] /\ cmem s' = omem O (S (S ev)) /\ cglo s' = oglo O (S (S ev))
    /\ cev s' = S (S (S ev))
  else
    o = ORet s' /\ cstk s' = [l] /\ cmem s' = p8_put mem l len v /\ cglo s' = glo /\ cev s' = ev
    /\ calls_at tr 77 = [] /\ calls_at tr 93 = [] /\ calls_at tr 117 = [].

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 push8_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    push8_post p8_len p8_cap p8_full p8_put p8_twice p8_small p8_newcap add32 sub32 mul32 shl32 word].

Ltac nf c :=
  eval cbv beta iota zeta delta [evals eval1 push8_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    push8_post p8_len p8_cap p8_full p8_put p8_twice p8_small p8_newcap add32 sub32 mul32 shl32 word] in c.

(* Decide the test the evaluation has come to, which must be `c`: as the
   instruction left 1 for true, or (the comparisons that are a negation) 0. *)
Ltac split_on c :=
  let c' := nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:?
  end;
  [change (is0 1) with false | change (is0 0) with true]; ev_norm.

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

Theorem push8_ends : forall al cp dc f s tr o,
  run uo bo O f (push8_tree al cp dc) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' -> push8_post (cloc s) (cmem s) (cglo s) (cev s) tr o s'.
Proof.
  intros al cp dc f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk] in Hs. subst stk.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (push8_tree al cp dc) _ tr o
                (eq_refl : loopfree (push8_tree al cp dc) = true) E Ho) as Ev.
  clear E Ho. cbn [cloc cmem cglo cev]. revert Ev. ev_norm.
  split_no (p8_full mem (loc 0)).
  - split_on (p8_small mem (loc 0)); leaf.
  - leaf.
Qed.

(* With more fuel than its 63 instructions, a run from an empty stack ends in
   a state: at its end, or in its return. *)
Theorem push8_halts : forall al cp dc s, cstk s = [] ->
  forall f, (63 < f)%nat ->
  exists tr s', run uo bo O f (push8_tree al cp dc) s = (tr, ONext s')
                \/ run uo bo O f (push8_tree al cp dc) s = (tr, ORet s').
Proof.
  intros al cp dc [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  rewrite (evals_run uo bo O f (push8_tree al cp dc) _ (eq_refl : loopfree (push8_tree al cp dc) = true) Hf).
  ev_norm.
  split_no (p8_full mem (loc 0)).
  - split_on (p8_small mem (loc 0)); eexists; eexists; left; reflexivity.
  - eexists; eexists; right; reflexivity.
Qed.

End Push8.

Print Assumptions push8_ends.
Print Assumptions push8_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, and the function it has copy
   the elements IS the copying routine of GuardPartCopy.v. *)
Definition module_push8s (wasm : list Z) (f al cp dc : Z) : Prop :=
  module_tree wasm f = Some (push8_tree al cp dc) /\ module_copies wasm cp.

Theorem module_push8_ends : forall wasm f al cp dc,
  module_push8s wasm f al cp dc ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' -> push8_post O (cloc s) (cmem s) (cglo s) (cev s) tr o s')
    /\ ((63 < fuel)%nat ->
        exists tr s', run uo bo O fuel tree s = (tr, ONext s') \/ run uo bo O fuel tree s = (tr, ORet s')).
Proof.
  intros wasm f al cp dc [Ht _] tree Ht' uo bo O fuel s Hs. rewrite Ht in Ht'. injection Ht' as <-. split.
  - intros tr o E s' Hs'. exact (push8_ends uo bo O al cp dc fuel s tr o E Hs s' Hs').
  - intros Hf. exact (push8_halts uo bo O al cp dc s Hs fuel Hf).
Qed.

(* A candidate: the function, and the three it calls (the allocator, the
   copying routine, the one that gives a block up). *)
Definition pcand8 : Type := (Z * Z * Z * Z)%type.

Definition push8s_all (wasm : list Z) (cs : list pcand8) : list (pcand8 * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (g : Z) =>
              (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, al, cp, dc) => (c, same (push8_tree al cp dc) f && same copy_tree cp)
                end) cs.

Theorem push8s_all_sound : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_all wasm cs) -> module_push8s wasm f al cp dc.
Proof.
  intros wasm cs f al cp dc H. unfold push8s_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (tab_is wasm f _ E1) | exact (tab_is wasm cp _ E2)].
Qed.

Print Assumptions module_push8_ends.
Print Assumptions push8s_all_sound.
