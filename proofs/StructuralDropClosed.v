(* Probe, not a gate: the release family asked of a MODULE'S OWN BYTES.

   StructuralDrop.v's `release_ok` is about a list of bytes. Which bytes a
   function of a shipped module has is, in proofs/check-shipped-routines.sh,
   what a tool wrote down (the anchor checker's dump). Here the kernel reads
   them itself: GuardModule.v's `body_at (code_of (sections_of wasm)) f` is the
   body of function f of the module `wasm`, after its declarations of locals.

   So the statement a module's file makes has ONE input beside the module's
   bytes: four numbers (the free's index, the exit's, the `dec`'s, and the list
   of functions asked about). It says:

     module_free wasm fr          function fr of the module decodes to
                                  StructuralRuntime.free_body
     module_dec wasm fr ex dec g  function dec of the module decodes to
                                  StructuralRuntime.dec_body, freeing through
                                  fr, exiting through ex, with global g read
                                  as the floor
     release_all wasm fr ex g fs  per function of fs: is its body, as the
                                  module ships it, a body of the release
                                  family, freeing through fr, exiting through
                                  ex, reading g as the floor

   and `release_all_sound` says what a `true` there is.

   NOT SAID: that fr, ex and dec are the functions the emitter means by those
   names (a wrong fr or dec makes `module_free` or `module_dec` false, and the
   file does not compile; a wrong ex makes `module_dec` false). The table of
   free lists is at 48, as in every shipped module. *)

From AlmideTrust Require Import GuardModule.
From AlmideTrust Require Import StructuralRuntime StructuralDecode StructuralShipped StructuralDrop.
From Stdlib Require Import ZArith List Bool.
Import ListNotations.
Open Scope Z_scope.

Definition body_of (wasm : list Z) (f : Z) : option (list Z) :=
  body_at (code_of (sections_of wasm)) f.

Definition module_free (wasm : list Z) (fr : Z) : Prop :=
  exists bs, body_of wasm fr = Some bs
             /\ sdecode_bytes free_naming bs = Some (free_body 48, no_roles).

Definition module_dec (wasm : list Z) (fr ex dec g : Z) : Prop :=
  exists bs, body_of wasm dec = Some bs
             /\ dec_verdict fr ex bs = Some (dec_body, [g], true).

(* The global the module's own `dec` reads as the floor (-1 when function dec
   is not the proven tree with those callees): a proposal, `module_dec` is the
   statement. *)
Definition floor_of (wasm : list Z) (fr ex dec : Z) : Z :=
  match body_of wasm dec with
  | Some bs => match dec_verdict fr ex bs with
               | Some (_, [g], true) => g
               | _ => -1
               end
  | None => -1
  end.

(* The module is read once; each function asked about is looked up in it. *)
Definition release_all (wasm : list Z) (fr ex g : Z) (fs : list Z) : list (Z * bool) :=
  let c := code_of (sections_of wasm) in
  map (fun f => (f, match body_at c f with
                    | Some bs => release_ok fr ex g bs
                    | None => false
                    end)) fs.

Theorem release_all_sound : forall wasm fr ex g fs f,
  In (f, true) (release_all wasm fr ex g fs) ->
  exists bs tail ro,
    body_of wasm f = Some bs
    /\ ddecode_bytes bs = Some (release_body fr tail, ro)
    /\ quiet_list tail = true
    /\ hands_list fr tail = true
    /\ d_floor ro = [g]
    /\ all_are ex (d_exit ro) = true.
Proof.
  intros wasm fr ex g fs f H. unfold release_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as [f' [E _]].
  injection E as E1 E2. subst f'. unfold body_of.
  destruct (body_at (code_of (sections_of wasm)) f) as [bs | ]; [ | discriminate E2 ].
  destruct (release_ok_sound _ _ _ _ E2) as [tail [ro [A [B [C [D X]]]]]].
  exists bs, tail, ro. repeat split; assumption.
Qed.

(* ── a module of two functions, the second a release body ──

   GuardModule.v's example module with its one defined function's body
   replaced: types `() -> ()`, one imported function, one defined function
   (index 1) with no locals declared. The body is StructuralDrop.v's
   `one_field`. *)
Definition one_field_module : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 4; 1; 96; 0; 0;
    2; 7; 1; 1; 97; 1; 98; 0; 0;
    3; 2; 1; 0;
    10; 60; 1; 58; 0 ] ++ one_field.

Example the_module_s_function_is_read : body_of one_field_module 1 = Some one_field.
Proof. reflexivity. Qed.

Example asked_of_the_module :
  release_all one_field_module 9 1 3 [1; 0; 2] = [(1, true); (0, false); (2, false)].
Proof. reflexivity. Qed.

Print Assumptions release_all_sound.
