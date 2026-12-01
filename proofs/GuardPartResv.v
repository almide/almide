(* Almide trust spine — the routine that makes room in a list, as it ships.

   Called with a list's block `l` (its length in bytes at +4, its capacity at
   +8) and a number of bytes `n`:

     n bytes of room   it returns `l`;
     else              it asks the allocator for a block of twice the
                       capacity (at least four times `n`; all ones when the
                       capacity has its top bit), has the copying routine
                       copy the elements there, and writes the length in the
                       new block; then, when `l` is at or above the floor
                       and its count is more than one, it calls the exit
                       with 1 and traps; otherwise it gives up `l` and
                       returns the new block.

   `resv_tree al cp ex dc g` is its 58 instructions, with the four functions
   it calls and the global that holds the floor. It holds no loop: what
   every run does is what GuardPartEval.v's `evals` computes of it.

     resv_ends    of every run from an empty stack that did not stop for
                  want of fuel: how it ends (a state, or the trap), and
                  exactly which calls were made -- at each the values
                  handed, the memory and the count of calls there.
     resv_halts   with more fuel than it has instructions, the run does not
                  stop for want of fuel.

   NOT SAID: what the four functions do (a call returns anything and leaves
   any memory); that `l` is a list. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal.
Import ListNotations.
Open Scope Z_scope.

Definition resv_tree (al cp ex dc g : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 4); NPlain 5 (QSet 2); NPlain 7 (QGet 0); NPlain 9 (QLoad 40
   8); NPlain 12 (QSet 3); NPlain 14 (QGet 3); NPlain 16 (QGet 2); NPlain 18 (QBin 107); NPlain 19 (QGet
   1); NPlain 21 (QBin 79); NIf 22 false false [NPlain 24 (QGet 0); NReturn 26] []; NPlain 28 (QConst
   4294967295); NPlain 30 (QGet 3); NPlain 32 (QConst 1); NPlain 34 (QBin 116); NPlain 35 (QGet 3);
   NPlain 37 (QConst 0); NPlain 39 (QBin 72); NPlain 40 QSelect; NPlain 41 (QSet 3); NPlain 43 (QGet 3);
   NPlain 45 (QGet 1); NPlain 47 (QConst 2); NPlain 49 (QBin 116); NPlain 50 (QBin 73); NIf 51 false
   false [NPlain 53 (QGet 1); NPlain 55 (QConst 2); NPlain 57 (QBin 116); NPlain 58 (QSet 3)] []; NPlain
   61 (QGet 3); NCall 63 al 1 1; NPlain 65 (QSet 4); NPlain 67 (QGet 4); NPlain 69 (QConst 12); NPlain
   71 (QBin 106); NPlain 72 (QGet 0); NPlain 74 (QConst 12); NPlain 76 (QBin 106); NPlain 77 (QGet 2);
   NCall 79 cp 3 0; NPlain 81 (QGet 4); NPlain 83 (QGet 2); NPlain 85 (QStore 54 4); NPlain 88 (QGet 0);
   NPlain 90 (QGGet g); NPlain 92 (QBin 79); NPlain 93 (QGet 0); NPlain 95 (QLoad 40 0); NPlain 98
   (QConst 1); NPlain 100 (QBin 75); NPlain 101 (QBin 113); NIf 102 false false [NPlain 104 (QConst 1);
   NCall 106 ex 1 0; NUnreachable 108] []; NPlain 110 (QGet 0); NCall 112 dc 1 0; NPlain 114 (QGet 4)].

(* ── the numbers ── *)

Definition rv_len (m : Z -> Z) (l : Z) : Z := word m (u32 l + 4).
Definition rv_cap (m : Z -> Z) (l : Z) : Z := word m (u32 l + 8).

(* Fewer than `n` bytes are left. *)
Definition rv_short (m : Z -> Z) (l n : Z) : bool := u32 (sub32 (rv_cap m l) (rv_len m l)) <? u32 n.

(* Twice the capacity; all ones when its top bit is set. *)
Definition rv_twice (m : Z -> Z) (l : Z) : Z :=
  if u32 (if s32 (rv_cap m l) <? s32 0 then 1 else 0) =? 0 then shl32 (rv_cap m l) 1 else 4294967295.
Definition rv_small (m : Z -> Z) (l n : Z) : bool := u32 (rv_twice m l) <? u32 (shl32 n 2).
Definition rv_newcap (m : Z -> Z) (l n : Z) : Z := if rv_small m l n then shl32 n 2 else rv_twice m l.

(* The block is below the floor; its count is more than one. *)
Definition rv_below (G : Z -> Z) (g l : Z) : bool := u32 l <? u32 (G g).
Definition rv_shared (M : Z -> Z) (l : Z) : bool := u32 1 <? u32 (word M (u32 l + 0)).

Section Resv.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* `l` given up (the fourth call's place, the third call made), and the new
   block returned. *)
Definition rv_giveup (l r : Z) (M2 : Z -> Z) (ev : nat) (tr : trace) (o : outcome) : Prop :=
  calls_at tr 106 = []
  /\ map cstk (calls_at tr 112) = [[l]] /\ map cmem (calls_at tr 112) = [M2]
  /\ map cev (calls_at tr 112) = [S (S ev)]
  /\ exists s', o = ONext s' /\ cstk s' = [r] /\ cmem s' = omem O (S (S ev)) /\ cglo s' = oglo O (S (S ev))
                /\ cev s' = S (S (S ev)).

Definition resv_post (g : Z) (loc mem glo : Z -> Z) (ev : nat) (tr : trace) (o : outcome) : Prop :=
  let l := loc 0 in
  let n := loc 1 in
  let len := rv_len mem l in
  if rv_short mem l n then
    let r := oval O ev 0%nat in
    let M2 := mstore (omem O (S ev)) 4 (u32 r + 4) len in
    map cstk (calls_at tr 63) = [[rv_newcap mem l n]]
    /\ map cmem (calls_at tr 63) = [mem] /\ map cev (calls_at tr 63) = [ev]
    /\ map cstk (calls_at tr 79) = [[len; add32 l 12; add32 r 12]]
    /\ map cmem (calls_at tr 79) = [omem O ev] /\ map cev (calls_at tr 79) = [S ev]
    /\ (if rv_below (oglo O (S ev)) g l then rv_giveup l r M2 ev tr o
        else if rv_shared M2 l then
          map cstk (calls_at tr 106) = [[1]] /\ map cmem (calls_at tr 106) = [M2]
          /\ map cev (calls_at tr 106) = [S (S ev)] /\ calls_at tr 112 = [] /\ o = OTrap
        else rv_giveup l r M2 ev tr o)
  else
    calls_at tr 63 = [] /\ calls_at tr 79 = [] /\ calls_at tr 106 = [] /\ calls_at tr 112 = []
    /\ exists s', o = ORet s' /\ cstk s' = [l] /\ cmem s' = mem /\ cglo s' = glo /\ cev s' = ev.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 resv_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    resv_post rv_giveup rv_len rv_cap rv_short rv_twice rv_small rv_newcap rv_below rv_shared
    add32 sub32 mul32 shl32 word].

Ltac nf c :=
  eval cbv beta iota zeta delta [evals eval1 resv_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    resv_post rv_giveup rv_len rv_cap rv_short rv_twice rv_small rv_newcap rv_below rv_shared
    add32 sub32 mul32 shl32 word] in c.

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

(* The test is the `and` of a negated comparison `a` and a comparison `b`. *)
Ltac split_and a b :=
  let a' := nf a in
  let b' := nf b in
  match goal with
  | |- context [is0 (Z.land (u32 (if a' then 0 else 1)) (u32 (if b' then 1 else 0)))] =>
      destruct a' eqn:?; destruct b' eqn:?
  end;
  try change (is0 (Z.land (u32 0) (u32 1))) with true;
  try change (is0 (Z.land (u32 0) (u32 0))) with true;
  try change (is0 (Z.land (u32 1) (u32 1))) with false;
  try change (is0 (Z.land (u32 1) (u32 0))) with true;
  ev_norm.

Ltac leaf :=
  let Ev := fresh "Ev" in
  intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- <-]; ev_norm;
  repeat match goal with
         | |- _ /\ _ => split
         | |- exists _, _ => eexists
         | |- _ = _ => reflexivity
         end.

Theorem resv_ends : forall al cp ex dc g f s tr o,
  run uo bo O f (resv_tree al cp ex dc g) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  resv_post g (cloc s) (cmem s) (cglo s) (cev s) tr o.
Proof.
  intros al cp ex dc g f [loc stk mem glo ev] tr o E Hs Ho. cbn [cstk] in Hs. subst stk.
  pose proof (run_evals uo bo O f (resv_tree al cp ex dc g) _ tr o
                (eq_refl : loopfree (resv_tree al cp ex dc g) = true) E Ho) as Ev.
  clear E Ho. cbn [cloc cmem cglo cev]. revert Ev. ev_norm.
  split_no (rv_short mem (loc 0) (loc 1)).
  - split_on (rv_small mem (loc 0) (loc 1));
      split_and (rv_below (oglo O (S ev)) g (loc 0))
                (rv_shared (mstore (omem O (S ev)) 4 (u32 (oval O ev 0%nat) + 4) (rv_len mem (loc 0))) (loc 0));
      leaf.
  - leaf.
Qed.

(* With more fuel than its 62 instructions, a run from an empty stack does
   not stop for want of fuel. *)
Theorem resv_halts : forall al cp ex dc g s, cstk s = [] ->
  forall f, (62 < f)%nat ->
  exists tr o, run uo bo O f (resv_tree al cp ex dc g) s = (tr, o) /\ o <> OFuel.
Proof.
  intros al cp ex dc g [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  rewrite (evals_run uo bo O f (resv_tree al cp ex dc g) _
             (eq_refl : loopfree (resv_tree al cp ex dc g) = true) Hf).
  ev_norm.
  split_no (rv_short mem (loc 0) (loc 1)).
  - split_on (rv_small mem (loc 0) (loc 1));
      split_and (rv_below (oglo O (S ev)) g (loc 0))
                (rv_shared (mstore (omem O (S ev)) 4 (u32 (oval O ev 0%nat) + 4) (rv_len mem (loc 0))) (loc 0));
      eexists; eexists; (split; [reflexivity | discriminate]).
  - eexists; eexists; (split; [reflexivity | discriminate]).
Qed.

End Resv.

Print Assumptions resv_ends.
Print Assumptions resv_halts.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, and the function it has copy
   the elements IS the copying routine of GuardPartCopy.v. *)
Definition module_resvs (wasm : list Z) (f al cp ex dc g : Z) : Prop :=
  module_tree wasm f = Some (resv_tree al cp ex dc g) /\ module_copies wasm cp.

Theorem module_resv_ends : forall wasm f al cp ex dc g,
  module_resvs wasm f al cp ex dc g ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) -> o <> OFuel ->
       resv_post O g (cloc s) (cmem s) (cglo s) (cev s) tr o)
    /\ ((62 < fuel)%nat -> exists tr o, run uo bo O fuel tree s = (tr, o) /\ o <> OFuel).
Proof.
  intros wasm f al cp ex dc g [Ht _] tree Ht' uo bo O fuel s Hs. rewrite Ht in Ht'. injection Ht' as <-. split.
  - intros tr o E Ho. exact (resv_ends uo bo O al cp ex dc g fuel s tr o E Hs Ho).
  - intros Hf. exact (resv_halts uo bo O al cp ex dc g s Hs fuel Hf).
Qed.

(* A candidate: the function; the four it calls (the allocator, the copying
   routine, the exit, the one that gives a block up); the floor's global. *)
Definition rcand : Type := (Z * Z * Z * Z * Z * Z)%type.

Definition resvs_all (wasm : list Z) (cs : list rcand) : list (rcand * bool) :=
  let MT := module_trees wasm in
  let same := fun (t0 : list node) (h : Z) =>
              (0 <=? h) && match tab MT h with Some t => tree_eqb t t0 | None => false end in
  map (fun c => match c with
                | (f, al, cp, ex, dc, g) => (c, same (resv_tree al cp ex dc g) f && same copy_tree cp)
                end) cs.

Theorem resvs_all_sound : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_all wasm cs) -> module_resvs wasm f al cp ex dc g.
Proof.
  intros wasm cs f al cp ex dc g H. unfold resvs_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; [exact (tab_is wasm f _ E1) | exact (tab_is wasm cp _ E2)].
Qed.

Print Assumptions module_resv_ends.
Print Assumptions resvs_all_sound.
