(* Almide trust spine — what a call on a path's way takes and leaves, read by
   the kernel from the module's own sections.

   GuardPath.v's `pdecs` passes a call of a function listed in `sigs`: the
   call takes that many operands and leaves a value or none. A wrong entry
   would have the run over expressions lose step with the stack, so the
   table is not taken from the proposer: `sigs_ok` reads the module's type
   section, import section and function section and holds only when every
   entry of the table is what those sections say.

     types    the CONTENT of the type section: a vector of function types,
              each 0x60, a vector of parameter types, a vector of result
              types;
     imports  the content of the import section: a vector of imports, each
              two names and a description (a function with its type index,
              a table, a memory, a global, a tag);
     funcs    the content of the function section: a vector of type indices.

   The function index space is the imported functions in order, then the
   defined ones. A value type is one byte (a number type, v128, funcref,
   externref); a section that holds anything else (a reference type with a
   heap type, a recursive type group, 64-bit limits) is not read, and then
   no table is accepted.

   Not here, and so trusted: that the three byte lists are those sections of
   the module the path's bytes are from (the same kind of trust as "these
   bytes are this function's body"). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow.
Import ListNotations.
Open Scope Z_scope.

Definition is_valtype (b : Z) : bool :=
  (b =? 127) || (b =? 126) || (b =? 125) || (b =? 124) || (b =? 123) || (b =? 112) || (b =? 111).

(* `n` value types. *)
Fixpoint valtypes (n : nat) (bs : list Z) : option (list Z) :=
  match n with
  | O => Some bs
  | S k =>
      match bs with
      | b :: r => if is_valtype b then valtypes k r else None
      | [] => None
      end
  end.

(* `n` function types: how many parameters and how many results each has. *)
Fixpoint functypes (n : nat) (bs : list Z) : option (list (nat * nat)) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match bs with
      | 96 :: r =>
          match uleb 5 r with
          | Some (np, r1) =>
              match valtypes (Z.to_nat np) r1 with
              | Some r2 =>
                  match uleb 5 r2 with
                  | Some (nr, r3) =>
                      match valtypes (Z.to_nat nr) r3 with
                      | Some r4 =>
                          match functypes k r4 with
                          | Some ts => Some ((Z.to_nat np, Z.to_nat nr) :: ts)
                          | None => None
                          end
                      | None => None
                      end
                  | None => None
                  end
              | None => None
              end
          | None => None
          end
      | _ => None
      end
  end.

Definition type_section (bs : list Z) : option (list (nat * nat)) :=
  match uleb 5 bs with
  | Some (n, r) => if n <? 100000 then functypes (Z.to_nat n) r else None
  | None => None
  end.

(* A name: its length, then that many bytes. *)
Definition name (bs : list Z) : option (list Z) :=
  match uleb 5 bs with
  | Some (n, r) =>
      if (Z.to_nat n <=? length r)%nat then Some (skipn (Z.to_nat n) r) else None
  | None => None
  end.

(* Limits: a flag (0: a minimum; 1: a minimum and a maximum), then those. *)
Definition limits (bs : list Z) : option (list Z) :=
  match bs with
  | 0 :: r => match uleb 5 r with Some (_, r1) => Some r1 | None => None end
  | 1 :: r =>
      match uleb 5 r with
      | Some (_, r1) => match uleb 5 r1 with Some (_, r2) => Some r2 | None => None end
      | None => None
      end
  | _ => None
  end.

(* `n` imports: the type index of each imported function, in order. *)
Fixpoint imports (n : nat) (bs : list Z) : option (list Z) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match name bs with
      | Some r1 =>
          match name r1 with
          | Some (0 :: r2) =>
              match uleb 5 r2 with
              | Some (t, r3) =>
                  match imports k r3 with Some ts => Some (t :: ts) | None => None end
              | None => None
              end
          | Some (1 :: rt :: r2) =>
              if (rt =? 112) || (rt =? 111) then
                match limits r2 with Some r3 => imports k r3 | None => None end
              else None
          | Some (2 :: r2) =>
              match limits r2 with Some r3 => imports k r3 | None => None end
          | Some (3 :: vt :: mu :: r2) =>
              if is_valtype vt && ((mu =? 0) || (mu =? 1)) then imports k r2 else None
          | Some (4 :: 0 :: r2) =>
              match uleb 5 r2 with Some (_, r3) => imports k r3 | None => None end
          | _ => None
          end
      | None => None
      end
  end.

Definition import_section (bs : list Z) : option (list Z) :=
  match bs with
  | [] => Some []                      (* a module with no import section *)
  | _ :: _ =>
      match uleb 5 bs with
      | Some (n, r) => if n <? 100000 then imports (Z.to_nat n) r else None
      | None => None
      end
  end.

(* `n` type indices. *)
Fixpoint indices (n : nat) (bs : list Z) : option (list Z) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match uleb 5 bs with
      | Some (t, r) => match indices k r with Some ts => Some (t :: ts) | None => None end
      | None => None
      end
  end.

Definition function_section (bs : list Z) : option (list Z) :=
  match uleb 5 bs with
  | Some (n, r) => if n <? 1000000 then indices (Z.to_nat n) r else None
  | None => None
  end.

(* What function `x` takes and leaves, by the sections. *)
Definition sig_in (ts : list (nat * nat)) (fs : list Z) (x : Z) : option (nat * nat) :=
  if x <? 0 then None
  else match nth_error fs (Z.to_nat x) with
       | Some t => if t <? 0 then None else nth_error ts (Z.to_nat t)
       | None => None
       end.

Definition entry_ok (ts : list (nat * nat)) (fs : list Z) (e : Z * (nat * bool)) : bool :=
  let '(x, (np, res)) := e in
  match sig_in ts fs x with
  | Some (np', nr') =>
      Nat.eqb np np' && (if res then Nat.eqb nr' 1 else Nat.eqb nr' 0)
  | None => false
  end.

Definition sigs_ok (types imps funcs : list Z) (sigs : list (Z * (nat * bool))) : bool :=
  match type_section types, import_section imps, function_section funcs with
  | Some ts, Some ims, Some fs => forallb (entry_ok ts (ims ++ fs)) sigs
  | _, _, _ => false
  end.

(* An entry `sigs_ok` accepts is the function's type as the sections give
   it: `np` parameters, and one result or none. *)
Theorem sigs_ok_sound : forall types imps funcs sigs x np res,
  sigs_ok types imps funcs sigs = true ->
  In (x, (np, res)) sigs ->
  exists ts ims fs nr,
    type_section types = Some ts
    /\ import_section imps = Some ims
    /\ function_section funcs = Some fs
    /\ sig_in ts (ims ++ fs) x = Some (np, nr)
    /\ nr = (if res then 1%nat else 0%nat).
Proof.
  intros types imps funcs sigs x np res H Hin. unfold sigs_ok in H.
  destruct (type_section types) as [ts|]; [| discriminate H].
  destruct (import_section imps) as [ims|]; [| discriminate H].
  destruct (function_section funcs) as [fs|]; [| discriminate H].
  rewrite forallb_forall in H. specialize (H _ Hin). unfold entry_ok in H.
  destruct (sig_in ts (ims ++ fs) x) as [[np' nr']|] eqn:Es; [| discriminate H].
  apply andb_prop in H. destruct H as [Hn Hr]. apply Nat.eqb_eq in Hn. subst np'.
  exists ts, ims, fs, nr'.
  split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
  split; [exact Es |].
  destruct res; apply Nat.eqb_eq in Hr; exact Hr.
Qed.

Print Assumptions sigs_ok_sound.

(* ── the whole table, made by the kernel ──

   A table a proposer gives says which calls a window may pass. For a
   statement about EVERY window (GuardReleaseNone.v: no certificate exists),
   the table must not be a choice: `sigs_all` is every function of the
   module that leaves at most one value, in the order of the index space,
   read from the sections. A function that leaves two values or more has no
   entry, and no window passes a call of it. *)
Fixpoint table_from (ts : list (nat * nat)) (fs : list Z) (x : Z) : list (Z * (nat * bool)) :=
  match fs with
  | [] => []
  | t :: r =>
      match (if t <? 0 then None else nth_error ts (Z.to_nat t)) with
      | Some (np, O) => (x, (np, false)) :: table_from ts r (x + 1)
      | Some (np, S O) => (x, (np, true)) :: table_from ts r (x + 1)
      | _ => table_from ts r (x + 1)
      end
  end.

Definition sigs_all (types imps funcs : list Z) : option (list (Z * (nat * bool))) :=
  match type_section types, import_section imps, function_section funcs with
  | Some ts, Some ims, Some fs => Some (table_from ts (ims ++ fs) 0)
  | _, _, _ => None
  end.

Lemma table_from_ok : forall ts fs pre,
  forallb (entry_ok ts (pre ++ fs)) (table_from ts fs (Z.of_nat (length pre))) = true.
Proof.
  intros ts fs. induction fs as [|t r IH]; intros pre; [reflexivity |].
  assert (Hrest : forallb (entry_ok ts (pre ++ t :: r))
                          (table_from ts r (Z.of_nat (length pre) + 1)) = true).
  { specialize (IH (pre ++ [t])).
    rewrite <- app_assoc in IH. cbn [app] in IH.
    rewrite length_app in IH. cbn [length] in IH.
    replace (Z.of_nat (length pre + 1)) with (Z.of_nat (length pre) + 1) in IH by lia.
    exact IH. }
  assert (Hat : sig_in ts (pre ++ t :: r) (Z.of_nat (length pre))
                = (if t <? 0 then None else nth_error ts (Z.to_nat t))).
  { unfold sig_in.
    destruct (Z.of_nat (length pre) <? 0) eqn:E; [apply Z.ltb_lt in E; lia |].
    rewrite Nat2Z.id.
    rewrite nth_error_app2 by lia. rewrite Nat.sub_diag. reflexivity. }
  cbn [table_from].
  destruct (if t <? 0 then None else nth_error ts (Z.to_nat t)) as [[np nr]|] eqn:Et;
    [| exact Hrest].
  destruct nr as [|[|nr]]; [| | exact Hrest].
  - cbn [forallb]. rewrite Hrest. unfold entry_ok. rewrite Hat.
    rewrite Nat.eqb_refl. reflexivity.
  - cbn [forallb]. rewrite Hrest. unfold entry_ok. rewrite Hat.
    rewrite Nat.eqb_refl. reflexivity.
Qed.

(* The kernel's own table is one `sigs_ok` accepts: every entry is the
   function's type as the sections give it. *)
Theorem sigs_all_ok : forall types imps funcs sg,
  sigs_all types imps funcs = Some sg -> sigs_ok types imps funcs sg = true.
Proof.
  intros types imps funcs sg H. unfold sigs_all in H. unfold sigs_ok.
  destruct (type_section types) as [ts|]; [| discriminate H].
  destruct (import_section imps) as [ims|]; [| discriminate H].
  destruct (function_section funcs) as [fs|]; [| discriminate H].
  injection H as <-.
  exact (table_from_ok ts (ims ++ fs) []).
Qed.

Print Assumptions sigs_all_ok.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* A module with three types: () -> (), (i32) -> i32, (i32 i64) -> (); one
   imported function of the second type (after an imported memory); and two
   defined functions of types 2 and 0. Function 0 is the import, 1 and 2 the
   defined ones. *)
Definition ex_types : list Z := [ 3; 96; 0; 0; 96; 1; 127; 1; 127; 96; 2; 127; 126; 0 ].
Definition ex_imports : list Z :=
  [ 2; 1; 101; 1; 109; 2; 0; 1; 1; 101; 1; 102; 0; 1 ].
Definition ex_funcs : list Z := [ 2; 2; 0 ].

Example the_sections_give_each_function_its_type :
  sigs_ok ex_types ex_imports ex_funcs
    [ (0, (1%nat, true)); (1, (2%nat, false)); (2, (0%nat, false)) ] = true.
Proof. vm_compute. reflexivity. Qed.

Example an_operand_too_many_is_refused :
  sigs_ok ex_types ex_imports ex_funcs [ (0, (2%nat, true)) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example a_value_the_function_does_not_leave_is_refused :
  sigs_ok ex_types ex_imports ex_funcs [ (1, (2%nat, true)) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example a_function_the_module_does_not_have_is_refused :
  sigs_ok ex_types ex_imports ex_funcs [ (3, (0%nat, false)) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The imported memory left out of the count: every index is one off, and
   the table is refused (function 0 would be the first defined one). *)
Example an_import_that_is_no_function_takes_no_index :
  sigs_ok ex_types ex_imports ex_funcs [ (0, (2%nat, false)) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A section with bytes left over is not read. *)
Example a_section_with_bytes_left_over_is_not_read :
  sigs_ok (ex_types ++ [0]) ex_imports ex_funcs [] = false.
Proof. vm_compute. reflexivity. Qed.

(* The kernel's own table for the same module. *)
Example the_kernel_makes_the_whole_table :
  sigs_all ex_types ex_imports ex_funcs
  = Some [ (0, (1%nat, true)); (1, (2%nat, false)); (2, (0%nat, false)) ].
Proof. vm_compute. reflexivity. Qed.

(* A function that leaves two values has no entry: types () -> (i32 i32) and
   () -> (), two defined functions. *)
Example a_function_that_leaves_two_values_has_no_entry :
  sigs_all [ 2; 96; 0; 2; 127; 127; 96; 0; 0 ] [ 0 ] [ 2; 0; 1 ]
  = Some [ (1, (0%nat, false)) ].
Proof. vm_compute. reflexivity. Qed.
