(* Almide trust spine — an access the FIELDS witness names, read from the
   SHIPPED BYTES and judged in the kernel.

   The FIELDS witness carries a layout table (per record, per case of a
   variant, per tuple: the payload's size and each field's offset and width)
   and, per construction site and per access, the field that is written or
   read. FieldCert.v's `check_fields_cert` judges the witness against its
   own table: every site fills every declared field, every access names a
   declared field. Nothing proven says the INSTRUCTION the anchor file names
   for such an event is an access of that field. The byte-level check holds
   each located event to its instruction (crates/almide-anchor-check/src/
   fields.rs); it is not proven.

   This file states the part of that binding that is arithmetic on the
   instruction's own bytes. For a function body and a located access
   `(p, o, w, z)` — the byte the instruction starts at, the field's offset
   in the payload and its width, the size of the payload its layout
   declares — `field_ok` holds when

     - byte `p` of the body is where an instruction starts (GuardAcquire.v's
       `starts`, a walk over the body's instructions);
     - that instruction is a load or a store (GuardWindow.v's `width` knows
       them) whose static offset is `12 + o` and which touches `w` bytes;
     - `0 <= o` and `o + w <= z`.

   `field_sound`: then, whatever address `a` the instruction is handed, every
   byte it touches lies in `[a + 12, a + 12 + z)`: inside the payload of a
   block of that layout whose base is `a`.

   What this does NOT say, and so is not claimed: that the address the
   instruction is handed IS the base of a live block of that layout (the
   witness's static typing, TRUSTED_BASE.md: "a block's static type is its
   layout"); that a variant's field past the tag is read only where the tag
   is its case's (fields.rs holds that to an enclosing test; nothing here
   does); nor anything about a site's allocation. It says the instruction
   the witness points at cannot reach outside the layout it was recorded
   with.

   Not here, and so trusted: that `body` is the bytes of the frame's
   function, that `p` is the instruction the anchor file names, and that
   `o`, `w`, `z` are the numbers of the witness's own layout line (the
   script reads all three). *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire.
Import ListNotations.
Open Scope Z_scope.

(* The load or store that starts at byte `p`: its static offset and the
   bytes it touches. *)
Definition access_at (body : list Z) (p : nat) : option (Z * Z) :=
  match skipn p body with
  | op :: r =>
      match width op with
      | Some w =>
          match memarg2 r with
          | Some (off, _) => Some (off, w)
          | None => None
          end
      | None => None
      end
  | [] => None
  end.

(* One located access: where its instruction starts, the field's offset in
   the payload, its width, and the payload size of its layout. *)
Definition facc : Type := (nat * Z * Z * Z)%type.

Definition field_ok (body : list Z) (c : facc) : bool :=
  let '(p, o, w, z) := c in
  starts (S (length body)) body p
  && match access_at body p with
     | Some (off, w') => (off =? 12 + o) && (w' =? w) && (0 <=? o) && (o + w <=? z)
     | None => false
     end.

Definition fields_ok (body : list Z) (cs : list facc) : bool :=
  forallb (field_ok body) cs.

Theorem field_sound : forall body p o w z,
  field_ok body (p, o, w, z) = true ->
  exists op r off r',
    skipn p body = op :: r
    /\ width op = Some w
    /\ memarg2 r = Some (off, r')
    /\ forall a x, a + off <= x < a + off + w -> a + 12 <= x < a + 12 + z.
Proof.
  intros body p o w z H. unfold field_ok in H.
  apply andb_prop in H. destruct H as [_ H].
  unfold access_at in H.
  destruct (skipn p body) as [|op r] eqn:Es; [discriminate H |].
  destruct (width op) as [w'|] eqn:Ew; [| discriminate H].
  destruct (memarg2 r) as [[off r']|] eqn:Em; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hz].
  apply andb_prop in H. destruct H as [H Ho].
  apply andb_prop in H. destruct H as [Hoff Hw].
  apply Z.eqb_eq in Hoff. apply Z.eqb_eq in Hw.
  apply Z.leb_le in Ho. apply Z.leb_le in Hz.
  subst w' off.
  exists op, r, (12 + o), r'. repeat split; auto; lia.
Qed.

Theorem fields_sound : forall body cs,
  fields_ok body cs = true ->
  forall p o w z, In (p, o, w, z) cs ->
    exists op r off r',
      skipn p body = op :: r
      /\ width op = Some w
      /\ memarg2 r = Some (off, r')
      /\ forall a x, a + off <= x < a + off + w -> a + 12 <= x < a + 12 + z.
Proof.
  intros body cs H p o w z Hin. unfold fields_ok in H.
  rewrite forallb_forall in H.
  exact (field_sound body p o w z (H (p, o, w, z) Hin)).
Qed.

Print Assumptions fields_sound.

(* ── the same check in one walk ──

   `fields_ok` walks to each located access from the body's first byte. A
   frame with hundreds of them in ten thousand bytes is the same question
   asked hundreds of times. `fields_walk` reads the body once: the located
   accesses come in the order of their bytes, and each is checked when the
   walk stands at its byte. A located access the walk never stands at (it
   lies inside an instruction, or out of order) is refused. *)

(* The located access at the head of `bs`. *)
Definition here_ok (bs : list Z) (o w z : Z) : bool :=
  match bs with
  | op :: r =>
      match width op with
      | Some w' =>
          match memarg2 r with
          | Some (off, _) => (off =? 12 + o) && (w' =? w) && (0 <=? o) && (o + w <=? z)
          | None => false
          end
      | None => false
      end
  | [] => false
  end.

(* `bs` is the body from byte `pos` on. The next instruction's length is
   what GuardAcquire.v's `step1x` consumes; the walk goes on from the bytes
   that many further, counted on `bs` itself. *)
Fixpoint fields_from (fuel : nat) (bs : list Z) (pos : nat) (cs : list facc) : bool :=
  match fuel with
  | O => false
  | S f =>
      match cs with
      | [] => true
      | (p, o, w, z) :: rest =>
          if Nat.eqb p pos then here_ok bs o w z && fields_from f bs pos rest
          else if (pos <? p)%nat then
            match step1x bs with
            | Some r =>
                let used := (length bs - length r)%nat in
                if (0 <? used)%nat then fields_from f (skipn used bs) (pos + used) cs else false
            | None => false
            end
          else false
      end
  end.

Definition fields_walk (body : list Z) (cs : list facc) : bool :=
  fields_from (S (length body + length cs)) body O cs.

Lemma here_sound : forall bs o w z,
  here_ok bs o w z = true ->
  exists op r off r',
    bs = op :: r
    /\ width op = Some w
    /\ memarg2 r = Some (off, r')
    /\ forall a x, a + off <= x < a + off + w -> a + 12 <= x < a + 12 + z.
Proof.
  intros bs o w z H. unfold here_ok in H.
  destruct bs as [|op r]; [discriminate H |].
  destruct (width op) as [w'|] eqn:Ew; [| discriminate H].
  destruct (memarg2 r) as [[off r']|] eqn:Em; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hz].
  apply andb_prop in H. destruct H as [H Ho].
  apply andb_prop in H. destruct H as [Hoff Hw].
  apply Z.eqb_eq in Hoff. apply Z.eqb_eq in Hw.
  apply Z.leb_le in Ho. apply Z.leb_le in Hz.
  subst w' off.
  exists op, r, (12 + o), r'. repeat split; auto; lia.
Qed.

Lemma fields_from_sound : forall fuel body bs pos cs,
  bs = skipn pos body ->
  fields_from fuel bs pos cs = true ->
  forall p o w z, In (p, o, w, z) cs -> here_ok (skipn p body) o w z = true.
Proof.
  induction fuel as [|f IH]; intros body bs pos cs Hbs H p o w z Hin; cbn [fields_from] in H.
  - discriminate H.
  - destruct cs as [|[[[p0 o0] w0] z0] rest]; [destruct Hin |].
    destruct (Nat.eqb p0 pos) eqn:Ep.
    + apply Nat.eqb_eq in Ep. subst p0.
      apply andb_prop in H. destruct H as [Hh Hr].
      destruct Hin as [Heq | Hin].
      * injection Heq as E1 E2 E3 E4. subst p o w z. rewrite <- Hbs. exact Hh.
      * exact (IH body bs pos rest Hbs Hr p o w z Hin).
    + destruct (pos <? p0)%nat; [| discriminate H].
      destruct (step1x bs) as [r|]; [| discriminate H].
      destruct (0 <? length bs - length r)%nat; [| discriminate H].
      refine (IH body (skipn (length bs - length r) bs) (pos + (length bs - length r))%nat
                 ((p0, o0, w0, z0) :: rest) _ H p o w z Hin).
      subst bs. rewrite skipn_skipn. f_equal. lia.
Qed.

Theorem fields_walk_sound : forall body cs,
  fields_walk body cs = true ->
  forall p o w z, In (p, o, w, z) cs ->
    exists op r off r',
      skipn p body = op :: r
      /\ width op = Some w
      /\ memarg2 r = Some (off, r')
      /\ forall a x, a + off <= x < a + off + w -> a + 12 <= x < a + 12 + z.
Proof.
  intros body cs H p o w z Hin. unfold fields_walk in H.
  apply (here_sound (skipn p body) o w z).
  exact (fields_from_sound _ body body O cs eq_refl H p o w z Hin).
Qed.

Print Assumptions fields_walk_sound.

(* ── `local.get 4 ; i64.load align=3 offset=20 ; drop`: the second field
      (offset 8, width 8) of a layout whose payload is 16 bytes ── *)
Example reads_the_second_field :
  fields_ok [ 32; 4; 41; 3; 20; 26 ] [ (2%nat, 8, 8, 16) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Controls: the same instruction is not the first field; is not a field
   of four bytes; does not fit a payload of twelve bytes; and a position
   inside an instruction, or at an instruction that is no access, is
   refused. *)
Example refuses_another_offset :
  fields_ok [ 32; 4; 41; 3; 20; 26 ] [ (2%nat, 0, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_another_width :
  fields_ok [ 32; 4; 41; 3; 20; 26 ] [ (2%nat, 8, 4, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_field_past_the_payload :
  fields_ok [ 32; 4; 41; 3; 20; 26 ] [ (2%nat, 8, 8, 12) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_position_inside_an_instruction :
  fields_ok [ 32; 41; 41; 3; 20; 26 ] [ (1%nat, 8, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_what_is_no_access :
  fields_ok [ 32; 4; 41; 3; 20; 26 ] [ (0%nat, 8, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The one-walk form on `local.get 4 ; i64.load offset=20 ; drop ;
   local.get 4 ; i32.load offset=12 ; drop`: both fields in the order of
   their bytes; and the same controls. *)
Example walks_two_fields :
  fields_walk [ 32; 4; 41; 3; 20; 26; 32; 4; 40; 2; 12; 26 ] [ (2%nat, 8, 8, 16); (8%nat, 0, 4, 16) ] = true.
Proof. vm_compute. reflexivity. Qed.

Example walk_refuses_out_of_order :
  fields_walk [ 32; 4; 41; 3; 20; 26; 32; 4; 40; 2; 12; 26 ] [ (8%nat, 0, 4, 16); (2%nat, 8, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example walk_refuses_a_position_inside_an_instruction :
  fields_walk [ 32; 41; 41; 3; 20; 26 ] [ (1%nat, 8, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example walk_refuses_a_field_past_the_payload :
  fields_walk [ 32; 4; 41; 3; 20; 26 ] [ (2%nat, 8, 8, 12) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example walk_refuses_what_is_no_access :
  fields_walk [ 32; 4; 41; 3; 20; 26 ] [ (0%nat, 8, 8, 16) ] = false.
Proof. vm_compute. reflexivity. Qed.
