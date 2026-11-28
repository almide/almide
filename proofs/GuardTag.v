(* ══════════════════════════════════════════════════════════════════════
   GuardTag.v — a variant's field past the tag is read or written only
   where the block's tag word is the field's case.

   The FIELDS witness locates `a<R> c<C> f<I>`: an access of field I of case
   C of variant R. GuardField.v judges that the located instruction is an
   access inside the case's layout. A variant of more than one case shares
   those bytes between cases, so a field past the tag (I >= 1) is the field
   the witness says only where the block's tag word is C.

   WHAT THE KERNEL COMPUTES, per access: a window of the body that ends in
   the access (GuardPath's `pdec` reads it; the proposer only says where it
   starts) is run as `prun` runs a path. The run keeps every condition the
   path passed. One of them has to be `i32.load offset=12 (A) == C`, not
   zero, with A the very expression the access is addressed by, and read
   from the memory the access itself reads (no store, no call and no
   forgetting of memory between the test and the access).

   WHAT IS PROVED (`tag_sound`): in every run of the window that reaches the
   access, the word at the access's address plus 12, as the memory then
   holds it, is C.

   WHAT IS NOT SHOWN. That the address is a live block of that variant (the
   representation, TRUSTED as in fields.rs), and that the tag word still
   holds the case its construction site stored. A window is a path: an
   access reached by a path the proposer did not give is not judged, and an
   access with no window is counted as not placed.
   ══════════════════════════════════════════════════════════════════════ *)
From Stdlib Require Import ZArith List Lia Bool.
Import ListNotations.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire.
Open Scope Z_scope.

(* ── the condition that is a tag test ── *)

(* `t` is `i32.eq (i32.load offset=12 (A), C)` over memory number `v`. *)
Definition tag_eq (v : nat) (A : ptm) (C : Z) (t : ptm) : bool :=
  match t with
  | XB BEq32 (XM v' op off A') (XK c) =>
      Nat.eqb v' v && (op =? 40) && (off =? 12) && ptm_eqb A' A && (c =? C)
  | _ => false
  end.

(* `t` not being zero says the tag test: it is the test, or it is a pick
   between a value and ZERO (`if (result i32) T else i32.const 0 end`, the AND
   a pattern test builds), where the picked value or the condition says it. *)
Fixpoint tag_says (v : nat) (A : ptm) (C : Z) (t : ptm) : bool :=
  tag_eq v A C t
  || match t with
     | XS a (XK z) c => (u32 z =? 0) && (tag_says v A C a || tag_says v A C c)
     | _ => false
     end.

Definition tag_fact (v : nat) (A : ptm) (C : Z) (f : bool * ptm) : bool :=
  fst f && tag_says v A C (snd f).

(* The expression the access is addressed by: the top of the stack for a
   load, the value under the stored one for a store. *)
Definition addr_of (f : fin) (st : list ptm) : option ptm :=
  match f, st with
  | FLoad _ _, a :: _ => Some a
  | FStore _ _, _ :: a :: _ => Some a
  | _, _ => None
  end.

(* `rest`: the bytes of the function after the window, which `pdec` reads
   only to find the end of a loop the window enters. *)
Definition tag_ok (alloc C : Z) (w rest : list Z) : bool :=
  match pdec alloc (S (length w + length rest)) w rest [] with
  | Some (ws, f) =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match addr_of f (pstk s) with
          | Some A => existsb (tag_fact (pmem s) A C) (pfacts s)
          | None => false
          end
      | None => false
      end
  | None => false
  end.

(* ── what a tag test that holds says ── *)

Lemma tag_eq_says : forall L0 G mem ret hav jv uo bo v A C t,
  tag_eq v A C t = true ->
  u32 (pden L0 G mem ret hav jv uo bo t) <> 0 ->
  u32 (mem v 40 (u32 (pden L0 G mem ret hav jv uo bo A) + 12)) = u32 C.
Proof.
  intros L0 G mem ret hav jv uo bo v A C t H Hn.
  destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
    try discriminate H.
  destruct o; try discriminate H.
  destruct a1 as [x | v1 g1 | z | v1 op1 off1 a2 | k | k x | k | o a2 | o a2 b2 | a2 b2 c2];
    try discriminate H.
  destruct b1 as [x | v2 g2 | z | v2 op2 off2 a3 | k | k x | k | o a3 | o a3 b3 | a3 b3 c3];
    try discriminate H.
  cbn [tag_eq] in H.
  apply andb_prop in H. destruct H as [H Hc].
  apply andb_prop in H. destruct H as [H Ha].
  apply andb_prop in H. destruct H as [H Hoff].
  apply andb_prop in H. destruct H as [Hv Hop].
  apply Nat.eqb_eq in Hv. apply Z.eqb_eq in Hop. apply Z.eqb_eq in Hoff. apply Z.eqb_eq in Hc.
  apply ptm_eqb_eq in Ha. subst v1 op1 off1 a2 z.
  cbn [pden bsem] in Hn.
  destruct (u32 (mem v 40 (u32 (pden L0 G mem ret hav jv uo bo A) + 12)) =? u32 C) eqn:E.
  - apply Z.eqb_eq in E. exact E.
  - exfalso. apply Hn. reflexivity.
Qed.

Lemma tag_says_says : forall L0 G mem ret hav jv uo bo v A C t,
  tag_says v A C t = true ->
  u32 (pden L0 G mem ret hav jv uo bo t) <> 0 ->
  u32 (mem v 40 (u32 (pden L0 G mem ret hav jv uo bo A) + 12)) = u32 C.
Proof.
  intros L0 G mem ret hav jv uo bo v A C t.
  induction t as [x | v1 g1 | z | v1 op1 off1 a1 IHa | k | k x | k | o a1 IHa | o a1 IHa b1 IHb
                 | a1 IHa b1 IHb c1 IHc];
    intros H Hn; cbn [tag_says] in H;
    apply orb_prop in H; destruct H as [H | H];
    try (exact (tag_eq_says L0 G mem ret hav jv uo bo v A C _ H Hn));
    try discriminate H.
  destruct b1 as [x | v2 g2 | z | v2 op2 off2 a3 | k | k x | k | o a3 | o a3 b3 | a3 b3 c3];
    try discriminate H.
  apply andb_prop in H. destruct H as [Hz H]. apply Z.eqb_eq in Hz.
  cbn [pden] in Hn.
  destruct (u32 (pden L0 G mem ret hav jv uo bo c1) =? 0) eqn:Ec.
  - exfalso. apply Hn. exact Hz.
  - apply Z.eqb_neq in Ec.
    apply orb_prop in H. destruct H as [H | H].
    + exact (IHa H Hn).
    + exact (IHc H Ec).
Qed.

(* In every run of the window that reaches the access: the stack holds the
   access's address where the access reads it, and the tag word at that
   address, in the memory the machine is now at (`mv`), is C. *)
Theorem tag_sound : forall alloc C w rest,
  tag_ok alloc C w rest = true ->
  exists ws f,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists a,
           (match f with
            | FLoad _ _ => exists r, stk = a :: r
            | FStore _ _ => exists x r, stk = x :: a :: r
            | _ => False
            end)
           /\ u32 (mem mv 40 (u32 a + 12)) = u32 C.
Proof.
  intros alloc C w rest H. unfold tag_ok in H.
  destruct (pdec alloc (S (length w + length rest)) w rest []) as [[ws f]|] eqn:Ed; [| discriminate H].
  exists ws, f. split; [reflexivity |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _ & Hf & _ & Hm & _).
  destruct (addr_of f (pstk s)) as [A|] eqn:Ea; [| discriminate H].
  apply existsb_exists in H. destruct H as [[b t] [Hin Hfact]].
  unfold tag_fact in Hfact. cbn [fst snd] in Hfact.
  apply andb_prop in Hfact. destruct Hfact as [Hb Ht]. subst b.
  rewrite Forall_forall in Hf. specialize (Hf _ Hin). unfold holds in Hf. cbn [fst snd] in Hf.
  pose proof (tag_says_says L0 G mem ret hav jv uo bo (pmem s) A C t Ht Hf) as Hsay.
  rewrite Hm in Hsay.
  exists (pden L0 G mem ret hav jv uo bo A). split; [| exact Hsay].
  destruct f as [| | off wd | off wd | g]; cbn [addr_of] in Ea; try discriminate Ea.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    injection Ea as Ea. subst t0.
    exists (map (pden L0 G mem ret hav jv uo bo) r0 ++ under). subst stk. reflexivity.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    destruct r0 as [|t1 r1]; [discriminate Ea |].
    injection Ea as Ea. subst t1.
    exists (pden L0 G mem ret hav jv uo bo t0), (map (pden L0 G mem ret hav jv uo bo) r1 ++ under).
    subst stk. reflexivity.
Qed.

Print Assumptions tag_sound.

(* ── a frame's accesses ──

   One certificate per access: where its window starts (`a`), where the
   access itself starts (`p`), and its case. The window is the bytes from
   `a` through the end of the instruction at `p`, which the kernel finds. *)
Definition tcert : Type := (nat * nat * Z)%type.

Definition tcert_ok (alloc : Z) (body : list Z) (c : tcert) : bool :=
  let '(a, p, C) := c in
  (a <=? p)%nat
  && starts (S (length body)) body a
  && starts (S (length body)) body p
  && match step1x (skipn p body) with
     | Some r =>
         let used := (length (skipn p body) - length r)%nat in
         (0 <? used)%nat && tag_ok alloc C (sub body a (p + used - a)) (skipn (p + used) body)
     | None => false
     end.

Definition tags_ok (alloc : Z) (body : list Z) (cs : list tcert) : bool :=
  forallb (tcert_ok alloc body) cs.

Theorem tags_sound : forall alloc body cs a p C,
  tags_ok alloc body cs = true ->
  In (a, p, C) cs ->
  exists n rest, tag_ok alloc C (sub body a n) rest = true.
Proof.
  intros alloc body cs a p C H Hin. unfold tags_ok in H.
  rewrite forallb_forall in H. specialize (H _ Hin). unfold tcert_ok in H.
  apply andb_prop in H. destruct H as [_ H].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate H].
  apply andb_prop in H. destruct H as [_ H].
  eexists. eexists. exact H.
Qed.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════
   `local.get 4 ; i32.load 2 12 ; i32.const 1 ; i32.eq ; if (result i64) ;
    local.get 4 ; i64.load 3 20 ; else ; i64.const 0 ; end ; drop ; end`:
   the field at +20 is read in the arm the tag test (== 1) leads into. *)
Example reads_under_its_tag_test :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 12%nat, 1) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The AND a pattern test builds, with a temporary in its first arm:
   `local.get 4 ; i32.load 2 4 ; i32.const 4 ; i32.eq ; if (result i32) ;
      local.get 4 ; i32.load 2 12 ; local.set 7 ; local.get 7 ; i32.load 2 12 ;
      i32.const 1 ; i32.eq ; else ; i32.const 0 ; end ;
    if (result i64) ; local.get 4 ; i32.load 2 12 ; local.set 7 ; local.get 7 ;
      i64.load 3 20 ; else ; i64.const 0 ; end ; drop ; end`:
   the element is loaded again in the second `if`, from the same memory. *)
Example reads_under_a_tag_test_in_an_and :
  tags_ok 5 [ 32; 4; 40; 2; 4; 65; 4; 70; 4; 127;
                32; 4; 40; 2; 12; 33; 7; 32; 7; 40; 2; 12; 65; 1; 70; 5; 65; 0; 11;
              4; 126; 32; 4; 40; 2; 12; 33; 7; 32; 7; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 40%nat, 1) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the same, where the other value of the pick is ONE: the
   condition being not zero then says nothing of the tag. *)
Example refuses_a_pick_whose_other_value_is_not_zero :
  tags_ok 5 [ 32; 4; 40; 2; 4; 65; 4; 70; 4; 127;
                32; 4; 40; 2; 12; 33; 7; 32; 7; 40; 2; 12; 65; 1; 70; 5; 65; 1; 11;
              4; 126; 32; 4; 40; 2; 12; 33; 7; 32; 7; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 40%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the certificate names another case. *)
Example refuses_another_case :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 12%nat, 2) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: a window that starts inside the arm has no test. *)
Example refuses_a_window_with_no_test :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (10%nat, 12%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the test is of another block (local 3) than the access (local 4). *)
Example refuses_a_test_of_another_block :
  tags_ok 5 [ 32; 3; 40; 2; 12; 65; 1; 70; 4; 126; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 12%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: a store between the test and the access (`local.get 4 ;
   i32.const 9 ; i32.store 2 12` in the arm): the memory the access reads is
   not the memory the test read. *)
Example refuses_a_store_between :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 32; 4; 65; 9; 54; 2; 12; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 19%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the access stands in the ELSE arm, where the test was zero. *)
Example refuses_the_other_arm :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 66; 0; 5; 32; 4; 41; 3; 20; 11; 26; 11 ]
    [ (0%nat, 15%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the local is assigned again between the test and the access
   (`local.get 3 ; local.set 4` in the arm): the access is addressed by
   another expression. *)
Example refuses_a_rebound_local :
  tags_ok 5 [ 32; 4; 40; 2; 12; 65; 1; 70; 4; 126; 32; 3; 33; 4; 32; 4; 41; 3; 20; 5; 66; 0; 11; 26; 11 ]
    [ (0%nat, 16%nat, 1) ] = false.
Proof. vm_compute. reflexivity. Qed.
