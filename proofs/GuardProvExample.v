(* Almide trust spine — an execution through the calls that exists, and what
   GuardProv.v's theorem says of it.

   `exec_r` (GuardCalleeExec.v) is this development's own account of a call,
   and `prov_exec` (GuardProv.v) is about every such execution. A statement
   about every member of an empty collection says nothing, so here is one
   member, built by hand, and the theorem's conclusion on it:

     the caller (function 5)   local 1 := alloc(16);
                               local 1 := f7(local 1, local 0);
                               load 4(local 1)
     the callee (function 7)   GuardProv.v's `ex_f7`: its first operand when
                               the second is not zero, else a block it
                               allocates

   entered with 1 in the caller's parameter, the allocator answering 1000.

     `x_exec`      this is an execution through the calls, two calls deep:
                   the callee's own run is exhibited, entered with the
                   caller's operands and ended on what the caller is given.
     `x_reached`   the run comes to the load, with 1000 as its address.
     `x_claim`     `prov_exec` on it: every time the run stands at the load,
                   the address is what a call of the allocator left in this
                   execution.
     `x_whole`     so 1000 is: `alloc_in` holds of it.

   What it does NOT say: one execution of two hand-written trees is not a
   module's. It shows that `exec_r` has a member with a call accounted for
   in it and that the theorem's conclusion is then a fact about a value the
   run really reaches. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec GuardProv.
Import ListNotations.
Open Scope Z_scope.

Definition xuo (a b : Z) : Z := 0.
Definition xbo (a b c : Z) : Z := 0.

Definition x_caller : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 6 (QGet 1); NPlain 8 (QGet 0); NCall 10 7 2 1; NPlain 12 (QSet 1);
   NPlain 14 (QGet 1); NPlain 16 (QLoad 40 4)].

(* The functions accounted for: the caller and the callee. The allocator
   (function 1) is not. *)
Definition x_trees (x : Z) : option (list node) :=
  if x =? 5 then Some x_caller else if x =? 7 then Some ex_f7 else None.

Definition zero (_ : Z) : Z := 0.

(* The caller is entered with 1 in its parameter. *)
Definition x_s : cst := mkC (fun x => if x =? 0 then 1 else 0) [] zero zero 0.

(* Every call leaves memory and the globals as they are, and 1000. *)
Definition x_O : orc := mkO (fun _ => zero) (fun _ => zero) (fun _ _ => 1000).

(* The callee is entered with the caller's two operands. *)
Definition x_s' : cst :=
  mkC (fun x => if x =? 0 then 1000 else if x =? 1 then 1 else 0) [] zero zero 0.

Definition x_tr : trace := fst (run xuo xbo x_O 20 x_caller x_s).
Definition x_o : outcome := snd (run xuo xbo x_O 20 x_caller x_s).
Definition x_tr' : trace := fst (run xuo xbo x_O 10 ex_f7 x_s').
Definition x_o' : outcome := snd (run xuo xbo x_O 10 ex_f7 x_s').

Definition x_sf : cst :=
  match x_o' with
  | ONext s => s
  | OBr _ s => s
  | ORet s => s
  | _ => x_s'
  end.

(* The callee's run comes to no call: it hands back its first operand. *)
Lemma x_exec_callee : exec_r xuo xbo x_trees [] 1 7 x_O 10 x_s' x_tr' x_o'.
Proof.
  cbn [exec_r]. exists ex_f7. split; [reflexivity |]. split; [apply surjective_pairing |].
  intros q x np nr y Hq Hy. exfalso.
  assert (Hp : In q (map fst x_tr')).
  { apply in_map_iff. exists (q, y). split; [reflexivity | exact Hy]. }
  vm_compute in Hq. destruct Hq as [Hq | []]. injection Hq as <- <- <- <-.
  vm_compute in Hp. repeat (destruct Hp as [Hp | Hp]; [discriminate Hp |]). exact Hp.
Qed.

(* What the caller's run finds at its two calls and at the load. *)
Lemma x_at : forall q y, In (q, y) x_tr ->
  (q = 2%nat -> cglo y = zero /\ length (cstk y) = 1%nat)
  /\ (q = 10%nat -> cstk y = [1; 1000] /\ cmem y = zero /\ cglo y = zero)
  /\ (q = 16%nat -> exists r, cstk y = 1000 :: r).
Proof.
  intros q y H. unfold x_tr in H. vm_compute in H.
  repeat (destruct H as [H | H];
          [injection H as <- <-; (split; [| split]); intro E; try discriminate E; clear E;
           first [ eexists; vm_compute; reflexivity
                 | (split; [| split]); vm_compute; reflexivity
                 | split; vm_compute; reflexivity ] |]).
  contradiction.
Qed.

Theorem x_exec : exec_r xuo xbo x_trees [] 2 5 x_O 20 x_s x_tr x_o.
Proof.
  cbn [exec_r]. exists x_caller. split; [reflexivity |]. split; [apply surjective_pairing |].
  intros q x np nr y Hq Hy. vm_compute in Hq.
  destruct Hq as [Hq | [Hq | []]]; injection Hq as <- <- <- <-.
  - (* the allocator: not accounted for *)
    destruct (x_at 2%nat y Hy) as [H2 _]. destruct (H2 eq_refl) as [Hg Hl].
    split; [rewrite Hl; lia |]. right. right. split; [lia |]. split; [reflexivity |].
    rewrite Hg. reflexivity.
  - (* the callee: its own execution *)
    destruct (x_at 10%nat y Hy) as (_ & H10 & _). destruct (H10 eq_refl) as (Hk & Hm & Hg).
    split; [rewrite Hk; cbn [length]; lia |]. left. split; [lia |].
    exists x_O, 10%nat, x_s', x_tr', x_o', x_sf.
    split; [exact x_exec_callee |]. split; [| split].
    + unfold entered. rewrite Hk, Hm, Hg. split; [reflexivity |]. split; [reflexivity |].
      intros i Hi. destruct i as [|[|i]]; [reflexivity | reflexivity | lia].
    + vm_compute. reflexivity.
    + unfold handed_back. split; [vm_compute; reflexivity |]. split; [vm_compute; reflexivity |].
      intros _. eexists. vm_compute. reflexivity.
Qed.

Example x_reached : exists x, In (16%nat, x) x_tr /\ nth_error (cstk x) 0 = Some 1000.
Proof.
  unfold x_tr. vm_compute. eexists. split; [do 8 right; left; reflexivity | reflexivity].
Qed.

(* The callee's summary, checked on its tree. *)
Lemma x_sm_ok : forall x l, sm_of ex_sm x = Some l -> x <> 1 ->
  0 <= x
  /\ exists tree n R,
       x_trees x = Some tree
       /\ seqa (an1 1 (sm_of ex_sm) 3 note_none) tree (init n) = Some R
       /\ exit_ok l R = true.
Proof.
  intros x l H _. cbn [sm_of ex_sm fst snd] in H. destruct (7 =? x) eqn:E; [| discriminate H].
  apply Z.eqb_eq in E. subst x. injection H as <-. split; [lia |].
  exists ex_f7, 2%nat. eexists. split; [reflexivity |].
  split; [vm_compute; reflexivity | vm_compute; reflexivity].
Qed.

(* What the checker accepts of the address at byte 16: what an allocation
   left (the callee's own), or what the allocation called with 16 left (the
   caller's, handed back by the callee). *)
Theorem x_claim : forall x v,
  In (16%nat, x) x_tr -> nth_error (cstk x) 0 = Some v ->
  from (cloc x_s) (alloc_in xuo xbo x_trees [] 1 2 5 x_O 20 x_s x_tr x_o)
       (alloc_in_sz xuo xbo x_trees [] 1 2 5 x_O 20 x_s x_tr x_o) [SFresh; SSized 16] v.
Proof.
  intros x v Hx Hn.
  assert (Ha : exists R, seqa (an1 1 (sm_of ex_sm) 3 (note_chk [(16, 0%nat, [SFresh; SSized 16])]))
                              x_caller (init 1) = Some R) by (eexists; vm_compute; reflexivity).
  destruct Ha as [R Ha].
  destruct (prov_exec xuo xbo x_trees [] 1 (sm_of ex_sm) 3 x_sm_ok 2 5 x_O 20 x_s x_tr x_o x_exec
              (note_chk [(16, 0%nat, [SFresh; SSized 16])]) (note_chk_stk _) x_caller 1%nat R eq_refl Ha)
    as [Hnoted _].
  exact (noted_chk _ _ _ _ x_tr Hnoted 16%nat 0%nat [SFresh; SSized 16] x v (or_introl eq_refl) Hx Hn).
Qed.

Theorem x_whole : alloc_in xuo xbo x_trees [] 1 2 5 x_O 20 x_s x_tr x_o 1000.
Proof.
  destruct x_reached as (x & Hx & Hn). destruct (x_claim x 1000 Hx Hn) as (r & Hr & Hv).
  destruct Hr as [<- | [<- | []]]; cbn [is_src] in Hv; [exact Hv |].
  exact (alloc_in_sz_in xuo xbo x_trees [] 1 2 5 x_O 20 x_s x_tr x_o 16 1000 Hv).
Qed.

(* And the sized source is not empty either: in this execution the
   allocator was called with 16 on top of the stack (byte 2) and left 1000. *)
Theorem x_sized : alloc_in_sz xuo xbo x_trees [] 1 2 5 x_O 20 x_s x_tr x_o 16 1000.
Proof.
  cbn [alloc_in_sz]. exists x_caller. split; [reflexivity |]. left.
  eexists 2%nat, 1%nat, _, _. split; [vm_compute; left; reflexivity |].
  split; [unfold x_tr; vm_compute; right; left; reflexivity |].
  split; reflexivity.
Qed.

Print Assumptions x_exec.
Print Assumptions x_whole.
Print Assumptions x_sized.
