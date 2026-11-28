(* Almide trust spine — showing a path's statement FALSE.

   A statement the kernel does not accept is not thereby false: the one
   proof script GuardPath.v has may not find a proof there is. To say a
   module is REFUSED for a reason, the statement has to be shown false: one
   state that passes every test on the path and leaves the access's range
   outside the block the statement names.

   `path_vc` quantifies over every entry state, memory, allocation result
   and forgotten value. `refute L m r` instantiates it with the locals `L`
   on entry, a memory in which every load reads `m`, every allocation
   returning `r`, and zero for everything else (the globals, what a block
   that is passed leaves in the locals it assigns, what an unread operator
   returns); computes what the path's tests and the range come to in that
   state; discharges the tests; and closes on the range, which lies outside.
   The kernel checks the resulting proof of `~ path_vc ...` like any other.

   Nothing is assumed here beyond GuardPath.v: a refuted statement is one
   `path_sound` could never have been applied to. *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath.
Import ListNotations.
Open Scope Z_scope.

Lemma path_vc_elim : forall alloc bs rest dst w ws f p,
  pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, f) ->
  pplan ws f dst w = Some p ->
  path_vc alloc bs rest dst w ->
  forall L0 G mem ret hav jv uo bo,
    (forall v a, 0 <= mem v 40 a < M32) ->
    vc_body L0 G mem ret hav jv uo bo p.
Proof.
  intros alloc bs rest dst w ws f p Hd Hp H. unfold path_vc in H. rewrite Hd, Hp in H. exact H.
Qed.

Ltac refute L m r :=
  let H := fresh "H" in
  intro H;
  lazymatch type of H with
  | path_vc ?alloc ?bs ?rest ?dst ?why =>
      let d := eval vm_compute in (pdec alloc (S (length bs + length rest)) bs rest []) in
      lazymatch d with
      | Some (?w, ?f) =>
          let p := eval vm_compute in (pplan w f dst why) in
          lazymatch p with
          | Some ?q =>
              let C := fresh "C" in
              assert (C : vc_body L (fun _ _ => 0) (fun _ _ _ => m) (fun _ => r) (fun _ _ => 0)
                                  (fun _ => 0) (fun _ _ => 0) (fun _ _ _ => 0) q)
                by (apply (path_vc_elim alloc bs rest dst why w f q);
                    [ vm_compute; reflexivity | vm_compute; reflexivity | exact H
                    | intros; unfold M32; lia ]);
              clear H;
              vm_compute in C;
              repeat match type of C with
                     | ?A -> ?B =>
                         let HA := fresh "HA" in
                         assert (HA : A) by (first [ reflexivity | discriminate
                                                   | (let X := fresh in intro X; discriminate X) ]);
                         specialize (C HA); clear HA
                     end;
              intuition (try discriminate; try congruence)
          | None => fail "the access has no such range, or the statement names an allocation the path does not make"
          end
      | None => fail "the bytes are not a path"
      end
  end.

(* `local.get 0 ; local.get 1 ; i32.add ; i32.load8_u offset=12`, the byte at
   index local 1 of the block local 0 holds, with no test in front: false,
   with a block of one byte at 16 and index 5. *)
Example an_untested_index_is_refuted :
  ~ path_vc 99 [ 32; 0; 32; 1; 106; 45; 0; 12 ] [] false (WLen 0 0).
Proof. refute (fun x : Z => if x =? 0 then 16 else 5) 1 1000. Qed.

Print Assumptions an_untested_index_is_refuted.
