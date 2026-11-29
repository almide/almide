(* Almide trust spine — a module's own bytes.

   GuardSigs.v reads what a call takes and leaves from the CONTENT of three
   sections, and GuardPathAdequate.v reads a function's tree from its BODY's
   bytes. Until here a script cut those four byte lists out of the module,
   and that they are the module's was trusted. This file has the kernel
   read them out of the module itself:

     module_ok wasm types imps funcs
         the module is framed as a module is (the eight bytes it starts
         with, then sections: an id, a size, that many bytes), and the
         contents of its type, import and function sections are those
         three lists;

     body_ok (code_of (sections_of wasm)) f body
         `body` is the instruction bytes of function `f`: the entry of the
         code section for it (the functions the module imports come first
         in the numbering, and have no entry), after the entry's
         declarations of locals.

   Both are computations the kernel runs on the module's bytes; the two
   theorems say what a `true` means. What is left to trust is that the
   bytes given are the shipped file's (its digest is printed beside every
   verdict). A module with two sections of one id, or with bytes after its
   last section's end, is not a valid module; this reader takes the first
   section of an id and does not look for that. *)

From Stdlib Require Import ZArith List Bool Lia.
From AlmideTrust Require Import GuardWindow GuardSigs.
Import ListNotations.
Open Scope Z_scope.

(* `\0asm`, version 1. *)
Definition header : list Z := [ 0; 97; 115; 109; 1; 0; 0; 0 ].

Fixpoint zlist_eqb (a b : list Z) : bool :=
  match a, b with
  | [], [] => true
  | x :: r, y :: s => (x =? y) && zlist_eqb r s
  | _, _ => false
  end.

Lemma zlist_eqb_eq : forall a b, zlist_eqb a b = true -> a = b.
Proof.
  induction a as [|x r IH]; intros [|y s] H; cbn [zlist_eqb] in H; try discriminate.
  - reflexivity.
  - apply andb_prop in H. destruct H as [Hx Hr].
    apply Z.eqb_eq in Hx. subst y. rewrite (IH s Hr). reflexivity.
Qed.

(* Exactly `n` bytes, and what follows them. *)
Fixpoint take (n : nat) (bs : list Z) : option (list Z * list Z) :=
  match n with
  | O => Some ([], bs)
  | S k =>
      match bs with
      | b :: r =>
          match take k r with
          | Some (h, t) => Some (b :: h, t)
          | None => None
          end
      | [] => None
      end
  end.

(* A size the bytes left can hold, as a number of bytes. *)
Definition sized (size : Z) (bs : list Z) : option nat :=
  if (0 <=? size) && (size <=? Z.of_nat (length bs)) then Some (Z.to_nat size) else None.

(* The sections, in order: each an id, a size, and that many bytes of
   content. `fuel`: a section is at least two bytes. *)
Fixpoint sections (fuel : nat) (bs : list Z) : option (list (Z * list Z)) :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | [] => Some []
      | id :: r =>
          match uleb 5 r with
          | Some (size, r1) =>
              match sized size r1 with
              | Some n =>
                  match take n r1 with
                  | Some (content, r2) =>
                      match sections f r2 with
                      | Some ss => Some ((id, content) :: ss)
                      | None => None
                      end
                  | None => None
                  end
              | None => None
              end
          | None => None
          end
      end
  end.

Definition module_sections (wasm : list Z) : option (list (Z * list Z)) :=
  match take 8 wasm with
  | Some (h, r) => if zlist_eqb h header then sections (S (length r)) r else None
  | None => None
  end.

(* The content of the first section with an id; nothing when there is none
   (a module with no imports has no import section). *)
Fixpoint section_of (id : Z) (ss : list (Z * list Z)) : list Z :=
  match ss with
  | [] => []
  | (i, c) :: r => if i =? id then c else section_of id r
  end.

Definition sections_of (wasm : list Z) : list (Z * list Z) :=
  match module_sections wasm with
  | Some ss => ss
  | None => []
  end.

Definition module_ok (wasm types imps funcs : list Z) : bool :=
  match module_sections wasm with
  | Some ss =>
      zlist_eqb (section_of 1 ss) types && zlist_eqb (section_of 2 ss) imps
      && zlist_eqb (section_of 3 ss) funcs
  | None => false
  end.

Theorem module_ok_sound : forall wasm types imps funcs,
  module_ok wasm types imps funcs = true ->
  module_sections wasm = Some (sections_of wasm)
  /\ section_of 1 (sections_of wasm) = types
  /\ section_of 2 (sections_of wasm) = imps
  /\ section_of 3 (sections_of wasm) = funcs.
Proof.
  intros wasm types imps funcs H. unfold module_ok, sections_of in *.
  destruct (module_sections wasm) as [ss|]; [| discriminate].
  apply andb_prop in H. destruct H as [H H3].
  apply andb_prop in H. destruct H as [H1 H2].
  repeat split; [exact (zlist_eqb_eq _ _ H1) | exact (zlist_eqb_eq _ _ H2) | exact (zlist_eqb_eq _ _ H3)].
Qed.

(* ── a function's body ── *)

(* `n` entries of the code section: each a size and that many bytes; and
   nothing after the last. *)
Fixpoint entries (n : nat) (bs : list Z) : option (list (list Z)) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match uleb 5 bs with
      | Some (size, r) =>
          match sized size r with
          | Some m =>
              match take m r with
              | Some (e, r') =>
                  match entries k r' with
                  | Some es => Some (e :: es)
                  | None => None
                  end
              | None => None
              end
          | None => None
          end
      | None => None
      end
  end.

Definition code_entries (code : list Z) : option (list (list Z)) :=
  match uleb 5 code with
  | Some (n, r) => match sized n r with Some k => entries k r | None => None end
  | None => None
  end.

(* An entry's instructions: what follows its declarations of locals (a
   count, then that many pairs of a count and one byte of value type). *)
Fixpoint skip_locals (n : nat) (bs : list Z) : option (list Z) :=
  match n with
  | O => Some bs
  | S k =>
      match uleb 5 bs with
      | Some (_, _ :: r) => skip_locals k r
      | _ => None
      end
  end.

Definition entry_body (e : list Z) : option (list Z) :=
  match uleb 5 e with
  | Some (n, r) => match sized n r with Some k => skip_locals k r | None => None end
  | None => None
  end.

(* How many functions the module imports, and the code section's entries. *)
Definition code_of (ss : list (Z * list Z)) : option (nat * list (list Z)) :=
  match import_section (section_of 2 ss), code_entries (section_of 10 ss) with
  | Some ims, Some es => Some (length ims, es)
  | _, _ => None
  end.

Definition body_at (c : option (nat * list (list Z))) (f : Z) : option (list Z) :=
  match c with
  | Some (nimp, es) =>
      let k := f - Z.of_nat nimp in
      if k <? 0 then None
      else match nth_error es (Z.to_nat k) with
           | Some e => entry_body e
           | None => None
           end
  | None => None
  end.

Definition body_ok (c : option (nat * list (list Z))) (f : Z) (body : list Z) : bool :=
  match body_at c f with
  | Some b => zlist_eqb b body
  | None => false
  end.

Theorem body_ok_sound : forall c f body, body_ok c f body = true -> body_at c f = Some body.
Proof.
  intros c f body H. unfold body_ok in H.
  destruct (body_at c f) as [b|]; [| discriminate].
  rewrite (zlist_eqb_eq _ _ H). reflexivity.
Qed.

(* ── a module of two functions ──

   Its type section holds `() -> ()`; it imports one function and one
   memory, and defines one function with two declarations of locals whose
   body is `local.get 0 ; drop ; end`. *)
Definition ex_module : list Z :=
  header
  ++ [ 1; 4; 1; 96; 0; 0 ]                                     (* type *)
  ++ [ 2; 14; 2; 1; 97; 1; 102; 0; 0; 1; 97; 1; 109; 2; 0; 1 ] (* import: a.f function 0, a.m memory *)
  ++ [ 3; 2; 1; 0 ]                                            (* function *)
  ++ [ 10; 11; 1; 9; 2; 1; 127; 2; 126; 32; 0; 26; 11 ].       (* code *)

Example the_kernel_reads_the_sections_and_the_body :
  module_ok ex_module [ 1; 96; 0; 0 ] [ 2; 1; 97; 1; 102; 0; 0; 1; 97; 1; 109; 2; 0; 1 ] [ 1; 0 ] = true
  /\ body_ok (code_of (sections_of ex_module)) 1 [ 32; 0; 26; 11 ] = true.
Proof. vm_compute. split; reflexivity. Qed.

(* Function 0 is the import: it has no body. And the body of function 1 is
   no other bytes. *)
Example an_import_has_no_body :
  body_at (code_of (sections_of ex_module)) 0 = None
  /\ body_ok (code_of (sections_of ex_module)) 1 [ 32; 0; 11 ] = false
  /\ body_at (code_of (sections_of ex_module)) 2 = None.
Proof. vm_compute. repeat split; reflexivity. Qed.

(* A section whose size runs past the module's end is not read; nor are
   bytes that do not start as a module does. *)
Example a_size_past_the_end_is_not_read :
  module_sections (header ++ [ 1; 9; 1; 96; 0; 0 ]) = None
  /\ module_sections [ 0; 97; 115; 109; 2; 0; 0; 0; 1; 4; 1; 96; 0; 0 ] = None.
Proof. vm_compute. split; reflexivity. Qed.

Print Assumptions module_ok_sound.
Print Assumptions body_ok_sound.
