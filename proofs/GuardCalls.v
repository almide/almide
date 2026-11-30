(* Almide trust spine — the closed theorems about one function, with their
   premise about calls said of the calls the run makes.

   GuardFunction.v's `function_keeps` and `function_keeps_args` take, of the
   calls, that the memory the oracle gives after ANY call number holds the
   bytes asked about as the function was ENTERED with them. That is more
   than a caller can say of a callee before the theorem itself is known: a
   call leaves the bytes as it FOUND them, and that they are then what the
   function was entered with is what is being proved.

   GuardCompose.v's `ckept` proves the frame from the weaker premise
   (`quiet`: each call the run comes to leaves the bytes as the state it was
   come to in had them). Here the two closed statements are said with it:

     `function_keeps_through`       no local named;
     `function_keeps_args_through`  besides, the twelve bytes at an address a
                                    local the tree never assigns held when
                                    the function was entered.

   Their terms are the module's bytes, the function's number, the
   allocator's number (and the certificates' list, which names the locals).
   What is asked of the reader is one sentence a call: this call left these
   bytes alone. Nothing is asked of a call the run does not make. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose.
Import ListNotations.
Open Scope Z_scope.

(* Both forms: of the whole run and the state it ends in (`keeps_through`),
   and of every state it comes to from what came before that state only
   (`keeps_upto`). *)
Definition function_keeps_through (wasm : list Z) (f alloc : Z) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ exists tree, module_tree wasm f = Some tree
       /\ keeps_through alloc H0 tree /\ keeps_upto alloc H0 tree.

Theorem judged_keeps_through : forall wasm f alloc H0,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  function_judged wasm f alloc H0 ->
  function_keeps_through wasm f alloc.
Proof.
  intros wasm f alloc H0 H1 Hh (tree & J & Ht & Hc & HJ).
  split; [exact H1 |]. exists H0. split; [exact Hh |]. exists tree. split; [exact Ht |].
  split; [exact (writes_kept_calls alloc H0 tree J Hc HJ) | exact (writes_kept_upto alloc H0 tree J Hc HJ)].
Qed.

Print Assumptions judged_keeps_through.

(* ── with writes named with a local ── *)

Definition keeps_held_through (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    quiet O P tree tr ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c b, In c J -> snd c = Some b ->
       forall y, In (fst (fst c), y) tr -> forall z, P z -> ~ held b y z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_held_calls : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  keeps_held_through alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hq Hsp Hfresh Hlow Hheld.
  apply (ckept uo bo O P (cmem s) fuel tree s tr o Hr (fun x _ => eq_refl)); [| exact Hq].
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

Print Assumptions writes_kept_held_calls.

(* The same up to a state the run comes to (GuardCompose.v's `keeps_upto`):
   the premises are about the events before that state only -- the calls met
   before it, the blocks allocated before it, the writes named with a local
   that were come to before it. *)
Definition keeps_held_upto (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
    quiet O P tree t1 ->
    in_space O alloc tree t1 ->
    (forall z, P z -> ~ in_fresh O alloc tree t1 z) ->
    (forall z, P z -> H0 <= z) ->
    (forall c b, In c J -> snd c = Some b ->
       forall y, In (fst (fst c), y) t1 -> forall z, P z -> ~ held b y z) ->
    forall z, P z -> cmem x z = cmem s z.

Theorem writes_kept_held_upto : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  keeps_held_upto alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr t1 p x t2 Etr Hq Hsp Hfresh Hlow Hheld.
  pose (fine := fun e : nat * cst => In e t1).
  destruct (kept_upto uo bo O P (cmem s) fine fuel tree s tr o Hr (fun z _ => eq_refl)) as [Hu _].
  - intros q i y Hi Hf lo n Ew z Hz Hin. unfold fine in Hf.
    unfold covered in Hcov. rewrite forallb_forall in Hcov. specialize (Hcov (q, i) Hi). cbn [fst snd] in Hcov.
    rewrite (wrange_writer i (cstk y) (lo, n) Ew) in Hcov.
    unfold named in Hcov. destruct (last_of i) as [fi|] eqn:El; [| discriminate Hcov].
    apply existsb_exists in Hcov. destruct Hcov as ([q' fi'] & Hc & Eq). cbn [fst snd] in Eq.
    apply andb_prop in Eq. destruct Eq as [Eq Ef]. apply Nat.eqb_eq in Eq. apply fin_eqb_eq in Ef. subst q' fi'.
    apply in_map_iff in Hc. destruct Hc as ([[q' fi'] ob] & E & Hc). cbn [fst] in E.
    injection E as E1 E2. subst q' fi'.
    rewrite Forall_forall in HJ. pose proof (HJ (q, fi, ob) Hc) as Hj. unfold judged_h in Hj. cbn [fst snd] in Hj.
    destruct (wrange_crange i fi (cstk y) lo n El Ew) as [Hn Hc'].
    assert (Hy : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hf).
    destruct (Hj uo bo O fuel s tr o Hr y Hy Hn) as (lo' & n' & Hc'' & Hsafe).
    rewrite Hc' in Hc''. injection Hc'' as <- <-.
    destruct (in_split _ _ Hf) as (ta & tb & Et1).
    assert (Etr' : tr = ta ++ (q, y) :: (tb ++ (p, x) :: t2)).
    { rewrite Etr, Et1, <- app_assoc. reflexivity. }
    assert (Hbefore : forall q' y', In (q', y') tr -> (cev y' < cev y)%nat -> In (q', y') t1).
    { intros q' y' Hin' Hlt. rewrite Et1. apply in_or_app. left.
      exact (fewer_calls_is_before uo bo O fuel tree s tr o Hr ta q y _ Etr' q' y' Hin' Hlt). }
    assert (Hspb : in_space_b O alloc tree tr (cev y)).
    { intros q' y' sz Hq' Ha' Hy' Hb. exact (Hsp q' y' sz (Hbefore q' y' Hq' Hb) Ha' Hy'). }
    destruct (Hsafe Hspb z Hin) as [(q' & y' & sz & Hq' & Ha' & Hy' & Hb & Hrange) | [Hl | Hh]].
    + apply (Hfresh z Hz). exists q', y', sz.
      split; [exact (Hbefore q' y' Hq' Hb) |]. split; [exact Ha' |]. split; [exact Hy' | exact Hrange].
    + specialize (Hlow z Hz). lia.
    + destruct ob as [b|]; [| contradiction].
      exact (Hheld (q, fi, Some b) b Hc eq_refl y Hf z Hz Hh).
  - intros q e y He Hf z Hz. exact (Hq q e y He Hf z Hz).
  - rewrite Etr in Hu.
    exact (upto_at P (cmem s) fine t1 (p, x) t2 Hu (proj2 (Forall_forall fine t1) (fun e He => He))).
Qed.

Print Assumptions writes_kept_held_upto.

(* `P`: bytes not among the twelve at an address a named local held WHEN THE
   FUNCTION WAS ENTERED; the calls, one by one. *)
Definition keeps_args_through (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    quiet O P tree tr ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c b, In c J -> snd c = Some b -> forall z, P z -> ~ held b s z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_args_calls : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  args_only tree J = true ->
  keeps_args_through alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ Ha uo bo O fuel s tr o P Hr Hq Hsp Hfresh Hlow Hheld.
  apply (writes_kept_held_calls alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hq Hsp Hfresh Hlow).
  intros c b Hc Eb y Hy z Hz Hh.
  unfold args_only in Ha. rewrite forallb_forall in Ha. specialize (Ha c Hc). rewrite Eb in Ha.
  destruct (base_local b) as [l|] eqn:El; [| discriminate Ha].
  destruct (local_kept uo bo O fuel tree s tr o l Hr Ha) as [Hk _].
  apply (Hheld c b Hc Eb z Hz).
  exact (held_same_local b l y s z El (Hk _ y Hy) Hh).
Qed.

Print Assumptions writes_kept_args_calls.

(* Up to a state the run comes to, with the locals' addresses taken when the
   function was entered. *)
Definition keeps_args_upto (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
    quiet O P tree t1 ->
    in_space O alloc tree t1 ->
    (forall z, P z -> ~ in_fresh O alloc tree t1 z) ->
    (forall z, P z -> H0 <= z) ->
    (forall c b, In c J -> snd c = Some b -> forall z, P z -> ~ held b s z) ->
    forall z, P z -> cmem x z = cmem s z.

Theorem writes_kept_args_upto : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  args_only tree J = true ->
  keeps_args_upto alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ Ha uo bo O fuel s tr o P Hr t1 p x t2 Etr Hq Hsp Hfresh Hlow Hheld.
  apply (writes_kept_held_upto alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr t1 p x t2 Etr Hq Hsp Hfresh Hlow).
  intros c b Hc Eb y Hy z Hz Hh.
  unfold args_only in Ha. rewrite forallb_forall in Ha. specialize (Ha c Hc). rewrite Eb in Ha.
  destruct (base_local b) as [l|] eqn:El; [| discriminate Ha].
  destruct (local_kept uo bo O fuel tree s tr o l Hr Ha) as [Hk _].
  apply (Hheld c b Hc Eb z Hz).
  assert (Hy' : In (fst (fst c), y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
  exact (held_same_local b l y s z El (Hk _ y Hy') Hh).
Qed.

Print Assumptions writes_kept_args_upto.

Definition function_keeps_args_through (wasm : list Z) (f alloc : Z) (J : list wcert) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ exists tree, module_tree wasm f = Some tree
       /\ keeps_args_through alloc H0 tree J /\ keeps_args_upto alloc H0 tree J.

Theorem function_keeps_args_through_intro : forall wasm types imps funcs f body tree alloc H0 J,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_of types imps funcs body = Some tree ->
  incb (poss tree) = true ->
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  args_only tree J = true ->
  function_keeps_args_through wasm f alloc J.
Proof.
  intros wasm types imps funcs f body tree alloc H0 J H1 Hh Hm Hb Ht Hi Hc HJ Ha.
  split; [exact H1 |]. exists H0. split; [exact Hh |]. exists tree. split.
  - exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hi).
  - split; [exact (writes_kept_args_calls alloc H0 tree J Hc HJ Ha)
           | exact (writes_kept_args_upto alloc H0 tree J Hc HJ Ha)].
Qed.

Print Assumptions function_keeps_args_through_intro.
