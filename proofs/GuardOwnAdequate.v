(* Almide trust spine — what a release call is handed, in every run of the
   function.

   GuardRelease.v's rule gives each release call of a body a certificate: the
   holder whose value the call is handed (a local, a payload word of the
   block a local holds, a global), shown by a window of the body's BYTES that
   GuardPath.v's machine runs (`rnode_ok`, `rnode_sound`). That theorem is
   about the machine: every run OF THE WINDOW'S INSTRUCTIONS leaves the
   holder's value on the stack. It does not say a run of the FUNCTION comes
   to the call through that window, in that state.

   Here the same check is made on the path as the function's TREE gives it
   (GuardWasmRef.v's `parse_body`, read by GuardPathAdequate.v's `walk`,
   through calls of other functions as GuardThrough.v reads them), and the
   statement is about the reference run:

     `rtree_ok`          the tree gives a path from byte `a` to the call at
                         byte `p`, the call is of function `r`, and GuardPath's
                         machine, run over that path, leaves the holder's
                         expression as the call's operand;

     `release_adequate`  then in EVERY run of the tree, each time the run comes
                         to the call at `p` with an operand on its stack, the
                         operand is the holder's value in the state the run
                         is in: what the local holds there, the word at that
                         offset of the block the local holds in the memory
                         the call finds, or what the global holds there.

   Nothing in the check or the theorem is about what the callee does: `r`
   may as well be the rc_inc routine, and the holder the one GuardAcquire.v's
   certificate names for an acquire (its three kinds of holder are these
   three). The probe asks both rules' calls.

   What it does NOT say. Which of the record's events the call is (the
   certificate's event number and `names`) is GuardRelease.v's matching, on
   the bytes, and is not restated here: this is one call's operand. The
   holder is a value, not a block: nothing says the local holds a live block.
   The reference run is this development's own definition (GuardWasmRef.v);
   a call of another function on the path leaves what an oracle says, any
   memory and any globals, and assigns no local of this function. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardThrough GuardModule GuardFunction.
Import ListNotations.
Open Scope Z_scope.

(* GuardRelease.v's `rnode_sound`, for any list of the machine's
   instructions: once the machine's symbolic run leaves the holder's
   expression on top, every run of those instructions leaves the holder's
   value there. *)
Lemma rheld_run : forall ws st t rr h,
  prun ws (mkP [] [] [] O O O []) = Some st ->
  pstk st = t :: rr ->
  rheld h (penv st) (pmem st) (pglo st) t = true ->
  forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
    qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
    exists a rr', stk = a :: rr' /\ rhanded mem G mv gv h loc a.
Proof.
  intros ws st t rr h Es Et H L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ st _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & Hl & _ & _ & Hm & Hg & _).
  rewrite Et in Hstk.
  exists (pden L0 G mem ret hav jv uo bo t), (map (pden L0 G mem ret hav jv uo bo) rr ++ under).
  split; [subst stk; reflexivity |].
  destruct h as [l | l off | g]; cbn [rheld rhanded] in *.
  - apply ptm_eqb_eq in H. subst t. symmetry. apply Hl.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [H Ha].
    apply andb_prop in H. destruct H as [H Hv].
    apply andb_prop in H. destruct H as [Ho Hoff].
    apply Z.eqb_eq in Ho. apply Z.eqb_eq in Hoff. apply Nat.eqb_eq in Hv.
    apply ptm_eqb_eq in Ha. subst op1 off1 v1 a1.
    cbn [pden]. rewrite <- Hl. rewrite Hm. reflexivity.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [Hx Hv].
    apply Z.eqb_eq in Hx. apply Nat.eqb_eq in Hv. subst g1 v1.
    cbn [pden]. rewrite Hg. reflexivity.
Qed.

(* The release rule's check of one call, on the path the function's tree
   gives from byte `a` to the call at byte `p` (through calls of other
   functions). *)
Definition rtree_ok (alloc r : Z) (a p : nat) (tree : list node) (h : rholder) : bool :=
  match tree_reading_c alloc a p tree with
  | WFound ws (FCall f) =>
      (f =? r)
      && match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => rheld h (penv s) (pmem s) (pglo s) t
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

(* The holder's value in a state of the reference run. *)
Definition handed_in (h : rholder) (x : cst) (v : Z) : Prop :=
  match h with
  | RLocal l => v = cloc x l
  | RWord l off => v = mload (cmem x) 40 (u32 (cloc x l) + off)
  | RGlobal g => v = cglo x g
  end.

Theorem release_adequate : forall alloc r a p tree h,
  incb (poss tree) = true ->
  rtree_ok alloc r a p tree h = true ->
  forall uo bo Or fuel s tr o,
    run uo bo Or fuel tree s = (tr, o) ->
    forall x, In (p, x) tr ->
    (1 <= length (cstk x))%nat ->
    exists v rest, cstk x = v :: rest /\ handed_in h x v.
Proof.
  intros alloc r a p tree h Hinc H uo bo Or fuel s tr o Hr x Hx Hlen.
  unfold rtree_ok in H.
  destruct (tree_reading_c alloc a p tree) as [ws fi | |] eqn:Et; try discriminate H.
  destruct fi as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [_ H].
  destruct (prun ws (mkP [] [] [] O O O [])) as [st|] eqn:Es; [| discriminate H].
  destruct (pstk st) as [|t rr] eqn:Ek; [discriminate H |].
  unfold tree_reading_c in Et.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Et].
  destruct (has p suf) eqn:Eh; [| discriminate Et].
  destruct (adequate_machine uo bo Or true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
              ws (FCall f) Hr (incb_nodup _ Hinc) Ef Eh Et x Hx)
    as (sa & Hh & loc & stk & v & mv & gv & log & below & Hq & Hl & Hs & Hm & Hg & _).
  destruct (rheld_run ws st t rr h Es Ek H (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo
              (cstk sa) loc stk v mv gv log Hq) as (a0 & rr' & Estk & Hhand).
  destruct (cstk x) as [|v0 rest] eqn:Ex; [cbn [length] in Hlen; lia |].
  exists v0, rest. split; [reflexivity |].
  rewrite Hs in Estk. cbn [app] in Estk. injection Estk as E0 _. subst a0.
  destruct h as [l | l off | g]; cbn [rhanded handed_in] in *.
  - rewrite Hhand. apply Hl.
  - rewrite Hhand, Hm, Hl. reflexivity.
  - rewrite Hhand, Hg. reflexivity.
Qed.

Print Assumptions release_adequate.

(* ══ ABOUT A MODULE'S OWN BYTES ════════════════════════════════════════

   `release_adequate` is about a tree, whatever it is a tree of. Closed: the
   tree is the one the kernel reads for function `f` out of the module's
   bytes (GuardFunction.v's `module_tree`: the sections, the function's
   entry of the code section, its instructions, each starting at a byte of
   its own). *)

Lemma module_tree_apart : forall wasm f tree,
  module_tree wasm f = Some tree -> incb (poss tree) = true.
Proof.
  intros wasm f tree H. unfold module_tree in H. cbv zeta in H.
  destruct (module_sections wasm); [| discriminate H].
  destruct (body_at (code_of (sections_of wasm)) f); [| discriminate H].
  destruct (tree_of _ _ _ _) as [t|]; [| discriminate H].
  destruct (incb (poss t)) eqn:E; [| discriminate H].
  injection H as <-. exact E.
Qed.

(* In every run of function `f` of the module, each time the run comes to
   the call at byte `p` with an operand on its stack, the operand is the
   holder's value in the state the run is in. *)
Definition call_handed (wasm : list Z) (f : Z) (p : nat) (h : rholder) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ forall uo bo Or fuel s tr o,
         run uo bo Or fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (1 <= length (cstk x))%nat ->
         exists v rest, cstk x = v :: rest /\ handed_in h x v.

Theorem call_handed_intro : forall wasm f alloc r a p h tree,
  module_tree wasm f = Some tree ->
  rtree_ok alloc r a p tree h = true ->
  call_handed wasm f p h.
Proof.
  intros wasm f alloc r a p h tree Ht H. exists tree. split; [exact Ht |].
  intros uo bo Or fuel s tr o Hr x Hx Hlen.
  exact (release_adequate alloc r a p tree h (module_tree_apart wasm f tree Ht) H uo bo Or fuel s tr o Hr x Hx Hlen).
Qed.

Print Assumptions call_handed_intro.

(* ══ A MOVED CREDIT ════════════════════════════════════════════════════

   GuardRelease.v's moved credit (`RMoved`): the record says the credit of a
   local was moved over a stretch of the body, and the call that releases it
   is handed what the local held where the stretch starts (byte `a`). That
   rule's own statement is about the window's machine. Here, on the tree:
   the path the function's tree gives from `a` to the call leaves, on the
   machine's stack, the value local `n` had when the machine started; and
   the machine started in a state the run was in at byte `a`. *)

Definition mtree_ok (alloc r : Z) (a p : nat) (tree : list node) (n : Z) : bool :=
  match tree_reading_c alloc a p tree with
  | WFound ws (FCall f) =>
      (f =? r)
      && match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => ptm_eqb t (XL n)
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

Lemma moved_run : forall ws st t rr n,
  prun ws (mkP [] [] [] O O O []) = Some st ->
  pstk st = t :: rr ->
  ptm_eqb t (XL n) = true ->
  forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
    qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
    exists rr', stk = L0 n :: rr'.
Proof.
  intros ws st t rr n Es Et H L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ st _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _).
  rewrite Et in Hstk. apply ptm_eqb_eq in H. subst t.
  exists (map (pden L0 G mem ret hav jv uo bo) rr ++ under). subst stk. reflexivity.
Qed.

(* In every run of the tree, each time the run comes to the call at byte `p`
   with an operand on its stack: the run was at byte `a` in some state `sa`,
   having made no more calls than it has now, and the operand is what local
   `n` held in `sa`.

   NOT said: that `sa` is the LAST state the run was at `a` in before this
   call (a loop that holds both may have come to `a` more than once); nor
   that local `n` held a live block there. *)
Theorem moved_adequate : forall alloc r a p tree n,
  incb (poss tree) = true ->
  mtree_ok alloc r a p tree n = true ->
  forall uo bo Or fuel s tr o,
    run uo bo Or fuel tree s = (tr, o) ->
    forall x, In (p, x) tr ->
    (1 <= length (cstk x))%nat ->
    exists v rest sa,
      cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n.
Proof.
  intros alloc r a p tree n Hinc H uo bo Or fuel s tr o Hr x Hx Hlen.
  unfold mtree_ok in H.
  destruct (tree_reading_c alloc a p tree) as [ws fi | |] eqn:Et; try discriminate H.
  destruct fi as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [_ H].
  destruct (prun ws (mkP [] [] [] O O O [])) as [st|] eqn:Es; [| discriminate H].
  destruct (pstk st) as [|t rr] eqn:Ek; [discriminate H |].
  unfold tree_reading_c in Et.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Et].
  destruct (has p suf) eqn:Eh; [| discriminate Et].
  destruct (adequate_machine_at uo bo Or true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
              ws (FCall f) Hr (incb_nodup _ Hinc) Ef Eh Et x Hx)
    as (sa & Hh & loc & stk & v & mv & gv & log & below & Hin & Hq & Hl & Hs & Hc).
  destruct (moved_run ws st t rr n Es Ek H (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo
              (cstk sa) loc stk v mv gv log Hq) as (rr' & Estk).
  destruct (cstk x) as [|v0 rest] eqn:Ex; [cbn [length] in Hlen; lia |].
  exists v0, rest, sa. split; [reflexivity |]. split; [exact Hin |]. split; [exact Hc |].
  rewrite Hs in Estk. cbn [app] in Estk. injection Estk as E0 _. exact E0.
Qed.

Print Assumptions moved_adequate.

(* Closed: about function `f` of the module's own bytes. *)
Definition call_moved (wasm : list Z) (f : Z) (a p : nat) (n : Z) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ forall uo bo Or fuel s tr o,
         run uo bo Or fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (1 <= length (cstk x))%nat ->
         exists v rest sa,
           cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n.

Theorem call_moved_intro : forall wasm f alloc r a p n tree,
  module_tree wasm f = Some tree ->
  mtree_ok alloc r a p tree n = true ->
  call_moved wasm f a p n.
Proof.
  intros wasm f alloc r a p n tree Ht H. exists tree. split; [exact Ht |].
  intros uo bo Or fuel s tr o Hr x Hx Hlen.
  exact (moved_adequate alloc r a p tree n (module_tree_apart wasm f tree Ht) H uo bo Or fuel s tr o Hr x Hx Hlen).
Qed.

Print Assumptions call_moved_intro.
