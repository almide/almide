(* ══════════════════════════════════════════════════════════════════════
   GuardHeader.v — an access to a block's header, through the very address a
   local holds or an allocation returned. A rule of POSITION ONLY.

   Every block starts with three words: the count of its references, its
   length, its capacity (twelve bytes; the payload follows). Four accesses
   in ten of the corpus are to one of those words, and no rule that places a
   range in a PAYLOAD says anything of them.

   WHAT THE KERNEL COMPUTES, per access: a window of the body that ends in
   the access is run as GuardPath's `prun` runs a path; the expression the
   access is addressed by has to be, with nothing added to it,

     `HBLocal l`   the value local `l` holds at the access,
     `HBWrap l`    the low 32 bits of the 64-bit value local `l` holds there
                   (a reference kept in a 64-bit slot), or
     `HBFresh k`   what the path's allocation number `k` returned,

   and the access's own offset and width keep it in the first twelve bytes.

   WHAT IS PROVED (`header_sound`): in every run of the window that reaches
   the access, the address on the stack is that value, and the bytes the
   access touches are `[a + off, a + off + width)` with `0 <= off` and
   `off + width <= 12`.

   WHAT IS NOT SHOWN, and it is most of what would make the access safe:
   that the local HOLDS A BLOCK at all, let alone a live one. For
   `HBFresh` the block is the one the allocator just returned (its routine
   is proven; the header is inside what it hands out). For `HBLocal` and
   `HBWrap` the rule says where in a block the access falls IF the local
   holds one; it reduces the access to that one premise and proves nothing
   of the premise. A count of accesses this rule accepts is a count of
   accesses so reduced, to be kept apart from a count of ranges placed in a
   payload by arithmetic.
   ══════════════════════════════════════════════════════════════════════ *)
From Stdlib Require Import ZArith List Lia Bool.
Import ListNotations.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardTag GuardStatic.
Open Scope Z_scope.

Inductive hbase : Type :=
  | HBLocal (l : Z)
  | HBWrap (l : Z)
  | HBFresh (k : nat).

Definition base_is (b : hbase) (e : list (Z * ptm)) (t : ptm) : bool :=
  match b with
  | HBLocal l => ptm_eqb t (plook e l)
  | HBWrap l =>
      match t with
      | XU UWrap a => ptm_eqb a (plook e l)
      | _ => false
      end
  | HBFresh k =>
      match t with
      | XA k' => Nat.eqb k' k
      | _ => false
      end
  end.

(* The same in the machine's own terms. *)
Definition based (ret : nat -> Z) (b : hbase) (loc : Z -> Z) (a : Z) : Prop :=
  match b with
  | HBLocal l => a = loc l
  | HBWrap l => a = u64 (loc l) mod M32
  | HBFresh k => a = ret k
  end.

(* `rest`: the bytes of the function after the window, which `pdec` reads
   only to find the end of a loop the window enters. *)
Definition header_ok (alloc : Z) (b : hbase) (w rest : list Z) : bool :=
  match pdec alloc (S (length w + length rest)) w rest [] with
  | Some (ws, f) =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match acc_of f, addr_of f (pstk s) with
          | Some (off, wd), Some A =>
              (0 <=? off) && (0 <? wd) && (off + wd <=? 12) && base_is b (penv s) A
          | _, _ => false
          end
      | None => false
      end
  | None => false
  end.

Theorem header_sound : forall alloc b w rest,
  header_ok alloc b w rest = true ->
  exists ws f off wd,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ acc_of f = Some (off, wd)
    /\ 0 <= off /\ 0 < wd /\ off + wd <= 12
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists a,
           (match f with
            | FLoad _ _ => exists r, stk = a :: r
            | FStore _ _ => exists x r, stk = x :: a :: r
            | _ => False
            end)
           /\ based ret b loc a.
Proof.
  intros alloc b w rest H. unfold header_ok in H.
  destruct (pdec alloc (S (length w + length rest)) w rest []) as [[ws f]|] eqn:Ed; [| discriminate H].
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  destruct (acc_of f) as [[off wd]|] eqn:Eacc; [| discriminate H].
  destruct (addr_of f (pstk s)) as [A|] eqn:Ea; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hb].
  apply andb_prop in H. destruct H as [H Hle].
  apply andb_prop in H. destruct H as [Hoff Hwd].
  apply Z.leb_le in Hoff. apply Z.ltb_lt in Hwd. apply Z.leb_le in Hle.
  exists ws, f, off, wd. split; [reflexivity |]. split; [exact Eacc |].
  split; [exact Hoff |]. split; [exact Hwd |]. split; [exact Hle |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H1 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H1 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & Hl & _).
  exists (pden L0 G mem ret hav jv uo bo A).
  split.
  - destruct f as [| | o1 w1 | o1 w1 | g]; cbn [addr_of] in Ea; try discriminate Ea.
    + destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
      injection Ea as Ea. subst t0.
      exists (map (pden L0 G mem ret hav jv uo bo) r0 ++ under). subst stk. reflexivity.
    + destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
      destruct r0 as [|t1 r1]; [discriminate Ea |].
      injection Ea as Ea. subst t1.
      exists (pden L0 G mem ret hav jv uo bo t0), (map (pden L0 G mem ret hav jv uo bo) r1 ++ under).
      subst stk. reflexivity.
  - destruct b as [l | l | k]; cbn [base_is based] in *.
    + apply ptm_eqb_eq in Hb. subst A. symmetry. apply Hl.
    + destruct A as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
        try discriminate Hb.
      destruct o; try discriminate Hb.
      apply ptm_eqb_eq in Hb. subst a1. cbn [pden usem]. rewrite <- Hl. reflexivity.
    + destruct A as [x | v1 g1 | z | v1 op1 off1 a1 | k' | k' x | k' | o a1 | o a1 b1 | a1 b1 c1];
        try discriminate Hb.
      apply Nat.eqb_eq in Hb. subst k'. reflexivity.
Qed.

Print Assumptions header_sound.

(* ── a function's accesses ──

   One certificate per access: what its address is, where its window starts
   (`a`) and where the access itself starts (`p`). The window is the bytes
   from `a` through the end of the instruction at `p`, which the kernel
   finds. *)
Definition hcert : Type := (hbase * nat * nat)%type.

Definition hcert_ok (alloc : Z) (body : list Z) (c : hcert) : bool :=
  let '(b, a, p) := c in
  (a <=? p)%nat
  && starts (S (length body)) body a
  && starts (S (length body)) body p
  && match step1x (skipn p body) with
     | Some r =>
         let used := (length (skipn p body) - length r)%nat in
         (0 <? used)%nat && header_ok alloc b (sub body a (p + used - a)) (skipn (p + used) body)
     | None => false
     end.

Definition headers_ok (alloc : Z) (body : list Z) (cs : list hcert) : bool :=
  forallb (hcert_ok alloc body) cs.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════ *)

(* `local.get 0 ; i32.load offset=4 ; drop ; end`: the length word of what
   local 0 holds. *)
Example the_length_word_of_what_a_local_holds :
  headers_ok 5 [ 32; 0; 40; 2; 4; 26; 11 ] [ (HBLocal 0, 0%nat, 2%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load offset=12`: the first payload word is no header
   word. *)
Example the_first_payload_word_is_refused :
  headers_ok 5 [ 32; 0; 40; 2; 12; 26; 11 ] [ (HBLocal 0, 0%nat, 2%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i64.load offset=8`: eight bytes from the capacity word run
   into the payload. *)
Example a_wide_load_that_runs_into_the_payload_is_refused :
  headers_ok 5 [ 32; 0; 41; 3; 8; 26; 11 ] [ (HBLocal 0, 0%nat, 2%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.const 8 ; i32.add ; i32.load offset=0`: something was
   added to what the local holds; the address is not the block's. *)
Example an_address_with_something_added_is_refused :
  headers_ok 5 [ 32; 0; 65; 8; 106; 40; 2; 0; 26; 11 ] [ (HBLocal 0, 0%nat, 5%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The certificate names local 1; the address is what local 0 holds. *)
Example the_local_named_must_be_the_one_read :
  headers_ok 5 [ 32; 0; 40; 2; 4; 26; 11 ] [ (HBLocal 1, 0%nat, 2%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; local.set 3 ; local.get 3 ; local.get 1 ; i32.store
   offset=0`: local 3 holds what local 0 held; either names the block. *)
Example a_copy_of_the_local_names_the_same_block :
  headers_ok 5 [ 32; 0; 33; 3; 32; 3; 32; 1; 54; 2; 0; 11 ]
    [ (HBLocal 3, 0%nat, 8%nat); (HBLocal 0, 0%nat, 8%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `i32.const 20 ; call 5 ; local.set 2 ; local.get 2 ; i32.const 1 ;
   i32.store offset=0`: the count word of the block allocation 0 returned. *)
Example the_count_word_of_a_block_just_allocated :
  headers_ok 5 [ 65; 20; 16; 5; 33; 2; 32; 2; 65; 1; 54; 2; 0; 11 ]
    [ (HBFresh 0, 0%nat, 10%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.wrap_i64 ; i32.load offset=4`: a reference kept in a
   64-bit local. *)
Example the_length_word_through_a_64_bit_local :
  headers_ok 5 [ 32; 0; 167; 40; 2; 4; 26; 11 ] [ (HBWrap 0, 0%nat, 3%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* A local the loop assigns is not known inside it on a later turn
   (`local.get 0 ; local.set 3 ; block ; loop ; local.get 3 ; i32.load
   offset=4 ; local.set 3 ; br 0 ; end ; end ; end`): what local 3 holds at
   the load is still what local 3 holds, whatever it is. *)
Example inside_a_loop_the_local_is_whatever_it_holds_there :
  headers_ok 5 [ 32; 0; 33; 3; 2; 64; 3; 64; 32; 3; 40; 2; 4; 33; 3; 12; 0; 11; 11; 11 ]
    [ (HBLocal 3, 0%nat, 10%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* ...and it is no longer what local 0 holds. *)
Example and_no_longer_what_the_other_local_holds :
  headers_ok 5 [ 32; 0; 33; 3; 2; 64; 3; 64; 32; 3; 40; 2; 4; 33; 3; 12; 0; 11; 11; 11 ]
    [ (HBLocal 0, 0%nat, 10%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.
