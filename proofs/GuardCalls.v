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

Definition function_keeps_through (wasm : list Z) (f alloc : Z) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ exists tree, module_tree wasm f = Some tree /\ keeps_through alloc H0 tree.

Theorem judged_keeps_through : forall wasm f alloc H0,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  function_judged wasm f alloc H0 ->
  function_keeps_through wasm f alloc.
Proof.
  intros wasm f alloc H0 H1 Hh (tree & J & Ht & Hc & HJ).
  split; [exact H1 |]. exists H0. split; [exact Hh |]. exists tree. split; [exact Ht |].
  exact (writes_kept_calls alloc H0 tree J Hc HJ).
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
  destruct (Hsafe Hsp x Hin) as [Hf | [Hl | Hh]].
  - exact (Hfresh x Hx Hf).
  - specialize (Hlow x Hx). lia.
  - destruct ob as [b|]; [| contradiction].
    exact (Hheld (q, fi, Some b) b Hc eq_refl y Hy x Hx Hh).
Qed.

Print Assumptions writes_kept_held_calls.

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

Definition function_keeps_args_through (wasm : list Z) (f alloc : Z) (J : list wcert) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ exists tree, module_tree wasm f = Some tree /\ keeps_args_through alloc H0 tree J.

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
  - exact (writes_kept_args_calls alloc H0 tree J Hc HJ Ha).
Qed.

Print Assumptions function_keeps_args_through_intro.
