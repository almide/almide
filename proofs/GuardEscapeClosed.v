(* Almide trust spine — GuardEscape.v's statement about a MODULE's bytes.

   `function_escapes wasm f alloc fm ...`: the kernel reads function `f`'s
   tree out of the module's own bytes (GuardFunction.v's `module_tree`: the
   module is framed as a module is, the body is the code section's entry, no
   two instructions at one byte), and that tree has a reference run, of the
   form `fm`, that comes to the access at byte `p` with the range outside
   the block the statement names (`escapes`, with the numeric instructions
   meaning what GuardWasmRefDiff.v's test against two engines takes them to
   mean).

   In the form `FromEntry np`, `np` is the number of parameters the module's
   own type, import and function sections give function `f`
   (`module_params`): the run starts with nothing on the stack and every
   local that is not one of `f`'s parameters zero.

   `alloc` is the module's allocator and not a number taken on trust: the
   function it names decodes, in the kernel, to the proven allocator
   (GuardFunction.v's `is_allocator`). Without that a statement about "a
   block the run allocated" would hold of a healthy function whenever
   `alloc` names a function the body does not call -- the run then makes no
   allocation, and every range is outside every block it made.

   `function_escapes_intro`: from the computations the probes make (the
   sections are the module's, the body is the function's, the body is a tree
   with no two instructions at one byte, the form is the function's, and the
   kernel's own run from a state written down).
   `function_escapes_refutes`: no path the rule reads the same way can have
   the statement accepted.

   The limits are GuardEscape.v's: a reference run is not a run of an
   engine; the state the run starts in is written down, not shown to be one
   a run of the whole module reaches; and the form `FromPath` is a run of
   the rest of a block, which a function that guards the access has too. *)

From Stdlib Require Import ZArith List PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate
  GuardWasmRefDiff GuardEscape GuardModule GuardFunction.
From AlmideTrust Require StructuralAlloc StructuralShipped.
Import ListNotations.
Open Scope Z_scope.

(* How many parameters function `f` takes, by the module's own sections. *)
Definition module_params (wasm : list Z) (f : Z) : option nat :=
  let ss := sections_of wasm in
  match type_section (section_of 1 ss), import_section (section_of 2 ss),
        function_section (section_of 3 ss) with
  | Some ts, Some ims, Some fs => option_map fst (sig_in ts (ims ++ fs) f)
  | _, _, _ => None
  end.

(* The form speaks of THIS function: an entry is an entry of a function of
   as many parameters as the module gives `f`. *)
Definition form_of (wasm : list Z) (f : Z) (fm : form) : Prop :=
  match fm with
  | FromEntry np => module_params wasm f = Some np
  | _ => True
  end.

Definition function_escapes (wasm : list Z) (f alloc : Z) (fm : form) (a p : nat) (dst : bool)
                            (w : why) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ form_of wasm f fm
    /\ (exists h, is_allocator wasm alloc h)
    /\ exists O, escapes uo_real bo_real O fm alloc tree a p dst w.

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

(* The form checked against sections given beside the module. *)
Definition form_ok (types imps funcs : list Z) (f : Z) (fm : form) : bool :=
  match fm with
  | FromEntry np =>
      match type_section types, import_section imps, function_section funcs with
      | Some ts, Some ims, Some fs =>
          match sig_in ts (ims ++ fs) f with
          | Some (np', _) => Nat.eqb np np'
          | None => false
          end
      | _, _, _ => false
      end
  | _ => true
  end.

Lemma form_ok_sound : forall wasm types imps funcs f fm,
  module_ok wasm types imps funcs = true ->
  form_ok types imps funcs f fm = true ->
  form_of wasm f fm.
Proof.
  intros wasm types imps funcs f fm Hm H.
  destruct fm as [| | np]; unfold form_of; try exact I.
  destruct (module_ok_sound wasm types imps funcs Hm) as (_ & E1 & E2 & E3).
  unfold module_params. cbv zeta. rewrite E1, E2, E3. unfold form_ok in H.
  destruct (type_section types) as [ts|]; [| discriminate H].
  destruct (import_section imps) as [ims|]; [| discriminate H].
  destruct (function_section funcs) as [fs|]; [| discriminate H].
  destruct (sig_in ts (ims ++ fs) f) as [[np' nr]|]; [| discriminate H].
  apply Nat.eqb_eq in H. subst np'. reflexivity.
Qed.

(* `abody`, `ex`, `h`: the allocator's body as the module ships it, the
   function its exits call, the global it bumps -- hints, each checked by the
   two computations that make `is_allocator`. *)
Theorem function_escapes_intro : forall wasm types imps funcs f body alloc fm a p dst w fuel locs img r
                                        abody ex h,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  incb (poss (tree_or_nil types imps funcs body)) = true ->
  form_ok types imps funcs f fm = true ->
  body_at (code_of (sections_of wasm)) alloc = Some abody ->
  StructuralShipped.alloc_verdict ex abody = Some (StructuralAlloc.alloc_body 48, [h; h; h; h], true) ->
  escapes_run fm alloc (tree_or_nil types imps funcs body) a p dst w fuel locs img r = true ->
  function_escapes wasm f alloc fm a p dst w.
Proof.
  intros wasm types imps funcs f body alloc fm a p dst w fuel locs img r abody ex h Hm Hb Hr Hi Hf Hab Hav He.
  exists (tree_or_nil types imps funcs body). split; [| split; [| split]].
  - exact (module_tree_intro wasm types imps funcs f body _ Hm Hb
             (tree_read_some types imps funcs body Hr) Hi).
  - exact (form_ok_sound wasm types imps funcs f fm Hm Hf).
  - exists h, ex, abody. split; [exact Hab | exact Hav].
  - exists (calls_reset (image_of img) r).
    exact (escapes_run_sound fm alloc _ a p dst w fuel locs img r He).
Qed.

(* An escape of the function entered is an escape of it from the top. *)
Lemma function_escapes_entry_top : forall wasm f alloc np a p dst w,
  function_escapes wasm f alloc (FromEntry np) a p dst w ->
  function_escapes wasm f alloc FromTop a p dst w.
Proof.
  intros wasm f alloc np a p dst w (tree & Ht & _ & Hal & O & He).
  exists tree. split; [exact Ht | split; [exact I | split; [exact Hal |]]].
  exists O. exact (escapes_entry_top uo_real bo_real O np alloc tree a p dst w He).
Qed.

Theorem function_escapes_refutes : forall wasm f alloc fm a p dst w tree bs rest,
  function_escapes wasm f alloc fm a p dst w ->
  module_tree wasm f = Some tree ->
  same_reading alloc a p tree bs rest ->
  ~ path_vc alloc bs rest dst w.
Proof.
  intros wasm f alloc fm a p dst w tree bs rest (tree' & Ht' & _ & _ & O & He) Ht Hs.
  rewrite Ht in Ht'. injection Ht' as E. subst tree'.
  exact (escapes_refutes uo_real bo_real O fm alloc a p tree bs rest dst w
           (module_tree_apart wasm f tree Ht) Hs He).
Qed.

Print Assumptions function_escapes_intro.
Print Assumptions function_escapes_refutes.
