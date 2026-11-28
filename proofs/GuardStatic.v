(* ══════════════════════════════════════════════════════════════════════
   GuardStatic.v — an access at a constant address lies below the heap.

   The runtime keeps a few words at fixed addresses (the free lists' heads,
   the buffers the print routines hand to the host). The heap starts where
   the allocator's bump frontier starts: the initial value of the global the
   allocator advances. An access whose address is a constant, and whose
   bytes end at or below that value, is in no block the allocator hands out.

   WHAT THE KERNEL COMPUTES, per access: a window of the body that ends in
   the access is run as GuardPath's `prun` runs a path; the expression the
   access is addressed by has to be a constant (through additions of
   constants), `c`, and `c + off + width <= H0`, `off` and the width being
   the access's own.

   WHAT IS PROVED (`static_sound`): in every run of the window that reaches
   the access, the address on the stack is `c`, and the bytes the access
   touches, `[c + off, c + off + width)`, lie in `[0, H0)`.

   WHAT IS NOT SHOWN. That `H0` is the initial value of the allocator's
   frontier global (the script reads the global section), and that every
   block the allocator hands out lies at or above it (the allocator's own
   theorems are about one call; this is a property of all of them together,
   not proved here). What else lives below `H0` (the data segments, the
   other fixed words) is not told apart: the claim is "not in the heap".
   ══════════════════════════════════════════════════════════════════════ *)
From Stdlib Require Import ZArith List Lia Bool.
Import ListNotations.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardTag.
Open Scope Z_scope.

(* A constant, through additions of constants: its value as an address. *)
Fixpoint const_addr (t : ptm) : option Z :=
  match t with
  | XK z => Some (z mod M32)
  | XB BAdd32 a b =>
      match const_addr a, const_addr b with
      | Some x, Some y => Some ((x + y) mod M32)
      | _, _ => None
      end
  | _ => None
  end.

Lemma const_addr_says : forall L0 G mem ret hav jv uo bo t c,
  const_addr t = Some c ->
  u32 (pden L0 G mem ret hav jv uo bo t) = c.
Proof.
  intros L0 G mem ret hav jv uo bo t.
  induction t as [x | v g | z | v op off a IHa | k | k x | k | o a IHa | o a IHa b IHb | a IHa b IHb c0 IHc];
    intros c H; cbn [const_addr] in H; try discriminate H.
  - injection H as H. subst c. reflexivity.
  - destruct o; try discriminate H.
    destruct (const_addr a) as [x|] eqn:Ea; [| discriminate H].
    destruct (const_addr b) as [y|] eqn:Eb; [| discriminate H].
    injection H as H. subst c.
    cbn [pden bsem]. rewrite (IHa x eq_refl), (IHb y eq_refl).
    unfold u32. apply Z.mod_mod. unfold M32. lia.
Qed.

(* The access's own offset and width. *)
Definition acc_of (f : fin) : option (Z * Z) :=
  match f with
  | FLoad off w => Some (off, w)
  | FStore off w => Some (off, w)
  | _ => None
  end.

(* `rest`: the bytes of the function after the window, which `pdec` reads
   only to find the end of a loop the window enters. *)
Definition static_ok (alloc H0 : Z) (w rest : list Z) : bool :=
  match pdec alloc (S (length w + length rest)) w rest [] with
  | Some (ws, f) =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match acc_of f, addr_of f (pstk s) with
          | Some (off, wd), Some A =>
              match const_addr A with
              | Some c => (0 <=? off) && (0 <=? wd) && (c + off + wd <=? H0)
              | None => false
              end
          | _, _ => false
          end
      | None => false
      end
  | None => false
  end.

(* In every run of the window that reaches the access: the stack holds the
   address where the access reads it, and the bytes the access touches lie
   in [0, H0). *)
Theorem static_sound : forall alloc H0 w rest,
  static_ok alloc H0 w rest = true ->
  exists ws f off wd,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ acc_of f = Some (off, wd)
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists a,
           (match f with
            | FLoad _ _ => exists r, stk = a :: r
            | FStore _ _ => exists x r, stk = x :: a :: r
            | _ => False
            end)
           /\ 0 <= u32 a + off
           /\ u32 a + off + wd <= H0.
Proof.
  intros alloc H0 w rest H. unfold static_ok in H.
  destruct (pdec alloc (S (length w + length rest)) w rest []) as [[ws f]|] eqn:Ed; [| discriminate H].
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  destruct (acc_of f) as [[off wd]|] eqn:Eacc; [| discriminate H].
  destruct (addr_of f (pstk s)) as [A|] eqn:Ea; [| discriminate H].
  destruct (const_addr A) as [c|] eqn:Ec; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hle].
  apply andb_prop in H. destruct H as [Hoff Hwd].
  apply Z.leb_le in Hoff. apply Z.leb_le in Hwd. apply Z.leb_le in Hle.
  exists ws, f, off, wd. split; [reflexivity |]. split; [exact Eacc |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H1 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H1 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _).
  pose proof (const_addr_says L0 G mem ret hav jv uo bo A c Ec) as Hc.
  assert (Hc0 : 0 <= c).
  { rewrite <- Hc. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. }
  exists (pden L0 G mem ret hav jv uo bo A). rewrite Hc.
  split; [| split; lia].
  destruct f as [| | o1 w1 | o1 w1 | g]; cbn [addr_of] in Ea; try discriminate Ea.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    injection Ea as Ea. subst t0.
    exists (map (pden L0 G mem ret hav jv uo bo) r0 ++ under). subst stk. reflexivity.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    destruct r0 as [|t1 r1]; [discriminate Ea |].
    injection Ea as Ea. subst t1.
    exists (pden L0 G mem ret hav jv uo bo t0), (map (pden L0 G mem ret hav jv uo bo) r1 ++ under).
    subst stk. reflexivity.
Qed.

Print Assumptions static_sound.

(* ── a function's accesses ──

   One certificate per access: where its window starts (`a`) and where the
   access itself starts (`p`). The window is the bytes from `a` through the
   end of the instruction at `p`, which the kernel finds. *)
Definition scert : Type := (nat * nat)%type.

Definition scert_ok (alloc H0 : Z) (body : list Z) (c : scert) : bool :=
  let '(a, p) := c in
  (a <=? p)%nat
  && starts (S (length body)) body a
  && starts (S (length body)) body p
  && match step1x (skipn p body) with
     | Some r =>
         let used := (length (skipn p body) - length r)%nat in
         (0 <? used)%nat && static_ok alloc H0 (sub body a (p + used - a)) (skipn (p + used) body)
     | None => false
     end.

Definition statics_ok (alloc H0 : Z) (body : list Z) (cs : list scert) : bool :=
  forallb (scert_ok alloc H0 body) cs.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════
   `i32.const 65808 ; local.get 0 ; i32.store 2 0 ; i32.const 65808 ;
    i32.load 2 4 ; drop ; end`, the heap starting at 393488. 65808 is the
   bytes 144 130 4. *)
Example a_store_and_a_load_below_the_heap :
  statics_ok 5 393488 [ 65; 144; 130; 4; 32; 0; 54; 2; 0; 65; 144; 130; 4; 40; 2; 4; 26; 11 ]
    [ (0%nat, 6%nat); (9%nat, 13%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the heap starts below the bytes the access touches. *)
Example refuses_bytes_in_the_heap :
  statics_ok 5 65810 [ 65; 144; 130; 4; 32; 0; 54; 2; 0; 65; 144; 130; 4; 40; 2; 4; 26; 11 ]
    [ (0%nat, 6%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The last byte may be the last below the heap; one more is refused. *)
Example accepts_bytes_that_end_where_the_heap_starts :
  statics_ok 5 65812 [ 65; 144; 130; 4; 32; 0; 54; 2; 0; 65; 144; 130; 4; 40; 2; 4; 26; 11 ]
    [ (0%nat, 6%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

Example refuses_one_byte_into_the_heap :
  statics_ok 5 65811 [ 65; 144; 130; 4; 32; 0; 54; 2; 0; 65; 144; 130; 4; 40; 2; 4; 26; 11 ]
    [ (0%nat, 6%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the address is a local, not a constant (`local.get 0 ;
   i32.load 2 4`). *)
Example refuses_an_address_that_is_not_a_constant :
  statics_ok 5 393488 [ 32; 0; 40; 2; 4; 26; 11 ] [ (0%nat, 2%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A local set to the constant before a loop and stored through inside it
   (`i32.const 65808 ; local.set 3 ; block ; loop ; local.get 3 ; local.get 0 ;
   i32.store 2 0 ; br 1 ; end ; end ; end`): the loop assigns no local 3, so
   the window that enters it still knows the address. *)
Example accepts_an_access_inside_a_loop :
  statics_ok 5 393488
    [ 65; 144; 130; 4; 33; 3; 2; 64; 3; 64; 32; 3; 32; 0; 54; 2; 0; 12; 1; 11; 11; 11 ]
    [ (0%nat, 14%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the loop assigns the local (`local.get 0 ; local.set 3` at its
   end), so on a later turn the address is not the constant. *)
Example refuses_a_local_the_loop_assigns :
  statics_ok 5 393488
    [ 65; 144; 130; 4; 33; 3; 2; 64; 3; 64; 32; 3; 32; 0; 54; 2; 0; 32; 0; 33; 3; 12; 0; 11; 11; 11 ]
    [ (0%nat, 14%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A constant plus a constant is a constant: `i32.const 65808 ; i32.const 4 ;
   i32.add ; i32.load 2 0`. *)
Example accepts_a_sum_of_constants :
  statics_ok 5 393488 [ 65; 144; 130; 4; 65; 4; 106; 40; 2; 0; 26; 11 ] [ (0%nat, 7%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.
