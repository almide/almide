(* Almide trust spine — GuardEscape.v's statement about a MODULE's bytes.

   `function_escapes wasm f ...`: the kernel reads function `f`'s tree out of
   the module's own bytes (GuardFunction.v's `module_tree`: the module is
   framed as a module is, the body is the code section's entry, no two
   instructions at one byte), and that tree has a run that comes to the
   access at byte `p` with the range outside the block the statement names
   (`escapes`, with the numeric instructions meaning what
   GuardWasmRefDiff.v's test against two engines takes them to mean).

   `function_escapes_intro`: from the four computations the probes make
   (the sections are the module's, the body is the function's, the body is a
   tree with no two instructions at one byte, and the kernel's own run from
   a state written down). `function_escapes_refutes`: no path the rule reads
   the same way can have the statement accepted.

   The limits are GuardEscape.v's: the state the run starts in is written
   down, not shown to be one a run of the whole module reaches. *)

From Stdlib Require Import ZArith List.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate
  GuardWasmRefDiff GuardEscape GuardModule GuardFunction.
Import ListNotations.
Open Scope Z_scope.

Definition function_escapes (wasm : list Z) (f alloc : Z) (a p : nat) (dst : bool) (w : why) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ exists O, escapes uo_real bo_real O alloc tree a p dst w.

Lemma module_tree_apart : forall wasm f tree,
  module_tree wasm f = Some tree -> incb (poss tree) = true.
Proof.
  intros wasm f tree H. unfold module_tree in H.
  destruct (module_sections wasm); [| discriminate H].
  destruct (body_at (code_of (sections_of wasm)) f) as [body |]; [| discriminate H].
  destruct (tree_of (section_of 1 (sections_of wasm)) (section_of 2 (sections_of wasm))
              (section_of 3 (sections_of wasm)) body) as [t |]; [| discriminate H].
  destruct (incb (poss t)) eqn:E; [| discriminate H].
  injection H as <-. exact E.
Qed.

Theorem function_escapes_intro : forall wasm types imps funcs f body alloc a p dst w fuel locs img r,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  incb (poss (tree_or_nil types imps funcs body)) = true ->
  escapes_run alloc (tree_or_nil types imps funcs body) a p dst w fuel locs img r = true ->
  function_escapes wasm f alloc a p dst w.
Proof.
  intros wasm types imps funcs f body alloc a p dst w fuel locs img r Hm Hb Hr Hi He.
  exists (tree_or_nil types imps funcs body). split.
  - exact (module_tree_intro wasm types imps funcs f body _ Hm Hb
             (tree_read_some types imps funcs body Hr) Hi).
  - exists (quiet (image_of img) r).
    exact (escapes_run_sound alloc _ a p dst w fuel locs img r He).
Qed.

Theorem function_escapes_refutes : forall wasm f alloc a p dst w tree bs rest,
  function_escapes wasm f alloc a p dst w ->
  module_tree wasm f = Some tree ->
  same_reading alloc a p tree bs rest ->
  ~ path_vc alloc bs rest dst w.
Proof.
  intros wasm f alloc a p dst w tree bs rest (tree' & Ht' & O & He) Ht Hs.
  rewrite Ht in Ht'. injection Ht' as E. subst tree'.
  exact (escapes_refutes uo_real bo_real O alloc a p tree bs rest dst w
           (module_tree_apart wasm f tree Ht) Hs He).
Qed.

Print Assumptions function_escapes_intro.
Print Assumptions function_escapes_refutes.
