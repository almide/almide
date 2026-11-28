(* Almide trust spine — a path's statement shown FALSE in a state one can
   write down.

   GuardPathRefute.v proves `~ path_vc ...`. Two things that leaves open:

     - `path_vc` is `False` by definition when the bytes are not a path, or
       when the access has no such range, or when the statement names an
       allocation the path does not make. `~ path_vc` holds there too, and
       says nothing of the module: the statement was not about anything.
     - its state gives every load the same value, whatever the address and
       the width: no memory of bytes reads that way.

   `path_false` says more, and only what a reader can check against the
   module: the bytes ARE a path (`pdec` reads them), the access HAS the
   range, and there is a state

       the locals on entry,
       a memory given as BYTES (an image from address 0, zero beyond it),
         read as GuardPathDiff.v's `ldsem` reads a memory of bytes: least
         byte first, the opcode's width, the opcode's extension,
       what each allocation returned,

   in which every test on the path passes and the range lies outside the
   block the statement names. `path_false_refutes`: such a statement is one
   `path_sound` could never have been applied to.

   What the state need NOT be: one a run of the whole module reaches. The
   statement is about every state the path could be entered in; a block
   whose width word is absurd refutes it as well as the defect does, and the
   fixture says in words which it is. *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff GuardPathRefute.
Import ListNotations.
Open Scope Z_scope.

Definition path_false (alloc : Z) (bs rest : list Z) (dst : bool) (w : why) : Prop :=
  exists ws f p,
    pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, f)
    /\ pplan ws f dst w = Some p
    /\ exists (L0 : Z -> Z) (img : list Z) (r : Z),
         forallb (fun b => (0 <=? b) && (b <? 256)) img = true
         /\ ~ vc_body L0 (fun _ _ => 0) (fun _ op a => ldsem img op a) (fun _ => r)
                      (fun _ _ => 0) (fun _ => 0) (fun _ _ => 0) (fun _ _ _ => 0) p.

Lemma byte_at_range : forall img a,
  forallb (fun b => (0 <=? b) && (b <? 256)) img = true -> 0 <= byte_at img a < 256.
Proof.
  intros img a H. unfold byte_at.
  destruct ((0 <=? a) && (a <? Z.of_nat (length img))); [| lia].
  rewrite forallb_forall in H.
  destruct (nth_in_or_default (Z.to_nat a) img 0) as [Hin | Hd].
  - specialize (H _ Hin). apply andb_prop in H. destruct H as [H1 H2].
    apply Z.leb_le in H1. apply Z.ltb_lt in H2. lia.
  - rewrite Hd. lia.
Qed.

Lemma load32_range : forall img a,
  forallb (fun b => (0 <=? b) && (b <? 256)) img = true -> 0 <= ldsem img 40 a < M32.
Proof.
  intros img a H. unfold ldsem. change (40 =? 40) with true. cbv iota.
  cbn [le_at].
  pose proof (byte_at_range img a H).
  pose proof (byte_at_range img (a + 1) H).
  pose proof (byte_at_range img (a + 1 + 1) H).
  pose proof (byte_at_range img (a + 1 + 1 + 1) H).
  unfold M32. lia.
Qed.

Theorem path_false_refutes : forall alloc bs rest dst w,
  path_false alloc bs rest dst w -> ~ path_vc alloc bs rest dst w.
Proof.
  intros alloc bs rest dst w (ws & f & p & Hd & Hp & L0 & img & r & Hb & Hn) H.
  apply Hn.
  apply (path_vc_elim alloc bs rest dst w ws f p Hd Hp H).
  intros v a. exact (load32_range img a Hb).
Qed.

Print Assumptions path_false_refutes.

(* `n` copies of the bytes `w`, one after another: a memory that reads the
   same word at every aligned address of its first bytes. *)
Fixpoint tile (n : nat) (w : list Z) : list Z :=
  match n with
  | O => []
  | S k => w ++ tile k w
  end.

(* The locals `L` on entry, the memory image `img`, every allocation
   returning `r`. *)
Ltac false_at L img r :=
  lazymatch goal with
  | |- path_false ?alloc ?bs ?rest ?dst ?why =>
      let d := eval vm_compute in (pdec alloc (S (length bs + length rest)) bs rest []) in
      lazymatch d with
      | Some (?w, ?f) =>
          let p := eval vm_compute in (pplan w f dst why) in
          lazymatch p with
          | Some ?q =>
              exists w, f, q;
              split; [ vm_compute; reflexivity |];
              split; [ vm_compute; reflexivity |];
              exists L, img, r;
              split; [ vm_compute; reflexivity |];
              let C := fresh "C" in
              intro C; vm_compute in C;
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
   with the block at 16, a length word of 1 (the four bytes at 20) and
   index 5. *)
Example an_untested_index_is_false :
  path_false 99 [ 32; 0; 32; 1; 106; 45; 0; 12 ] [] false (WLen 0 0).
Proof.
  false_at (fun x : Z => if x =? 0 then 16 else 5)
           [ 0;0;0;0; 0;0;0;0; 0;0;0;0; 0;0;0;0; 0;0;0;0; 1;0;0;0 ] 1000.
Qed.

(* Bytes that are no path are not thereby a false statement: `path_false`
   has no proof for them (while `~ path_vc` holds of them trivially). *)
Example bytes_that_are_no_path_are_not_refuted_by_being_unreadable :
  ~ path_vc 99 [ 32; 0; 16; 5; 40; 2; 0 ] [] false (WLen 0 0)
  /\ ~ path_false 99 [ 32; 0; 16; 5; 40; 2; 0 ] [] false (WLen 0 0).
Proof.
  split.
  - intro H. exact H.
  - intros (ws & f & p & Hd & _). vm_compute in Hd. discriminate Hd.
Qed.
