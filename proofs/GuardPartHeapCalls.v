(* Almide trust spine — a call of the allocator, and a call of the free
   routine, in an execution that follows its calls: what the call leaves of
   memory, from the routine's own theorem.

   GuardCalleeExec.v's `exec_r` says, of every call a function's run comes
   to, that it is an execution of the function called, entered with the
   memory, the globals and the operands of the call, whose end the caller
   goes on with. Here that is put together with what GuardAllocRun.v and
   GuardFreeRun.v show of the two routines' own trees:

     alloc_answer what a routine's theorem asks of the answer to its call of
                  the allocator (the memory, the globals and the value the
                  caller goes on with): it is THE END OF A RUN of the
                  allocator's tree, from the memory and the globals the call
                  was come to with the size asked, that returns a block and
                  leaves every byte as the call found it but the block's
                  twelve header bytes and the list heads at 48..99
                  (GuardAllocRun.v's `returned`). A run that comes to no
                  call, no growing of memory and no loop is such a run
                  (`alloc_writes`); so is one that grows memory, when the
                  growing leaves memory as it was (GuardPartAllocGrow.v).
     answer_frame of such an answer, the tree one `alloc_writes` holds of:
                  every byte the caller goes on with is the call's, except
                  the twelve bytes at the value answered (the header of the
                  block returned) and the list heads at 48..99.
     call_alloc_answer, call_alloc
                  a call of that function, followed: when EVERY run of the
                  tree from the call's memory, globals and size comes to no
                  call, no growing of memory and no loop, the answer is such
                  an answer. (That holds of a state from which the allocator
                  takes a block off a class's list: it asks nothing of what
                  the run is told. It does NOT hold when the allocator takes
                  from the frontier: there the run asks the size of memory,
                  and an answer too small sends it to grow memory -- which
                  in the reference run may leave any memory. So the
                  routines' theorems ask `alloc_answer`, not this.)
     call_free    a call of a function whose tree is the free routine's,
                  followed, the block on top of the stack, the block's
                  capacity word at most 65524, `i32.clz` the count of leading
                  zeros: every byte the caller goes on with is the call's,
                  except the block's first payload word and the list heads.

   Each takes the call's line of `exec_r` as its last premise (as
   GuardPartGrow.v's `call_copy` does), so it is used at a call of any
   routine's tree.

   NOT SAID: where the block the allocator answers lies, or that it is free;
   that the answer IS such an answer in a given execution (`exec_r` says the
   call is some execution of the allocator; one that grew memory, or walked
   the large list, is not of this kind); anything of the globals (the
   allocator moves the heap's frontier). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardPartFreeTop GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot.
Import ListNotations.
Open Scope Z_scope.

Section HeapCalls.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* `exec_r`'s line for one call: the function `c`, come to in the state `y`,
   taking `np` operands and leaving `nr`, in an execution whose callees are
   followed to the depth `d`. *)
Definition call_line (d : nat) (Or : orc) (c : Z) (np nr : nat) (y : cst) : Prop :=
  (np <= length (cstk y))%nat
  /\ ((0 <= c
       /\ exists O' fuel' s' tr' o' sf,
            exec_r uo bo trees tbl d c O' fuel' s' tr' o'
            /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
      \/ (c < 0
          /\ exists t O' fuel' s' tr' o' sf,
               In t tbl /\ exec_r uo bo trees tbl d t O' fuel' s' tr' o'
               /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
               /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
      \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y)).

Definition alloc_answer (ta : list node) (Or : orc) (e : nat) (mem glo : Z -> Z) (n : Z) : Prop :=
  exists O' fuel' s0 tr0 o0 sf,
    run uo bo O' fuel' ta s0 = (tr0, o0) /\ cmem s0 = mem /\ cglo s0 = glo /\ cloc s0 0 = n
    /\ returned mem sf
    /\ outst o0 sf /\ omem Or e = cmem sf /\ oglo Or e = cglo sf
    /\ exists rest, cstk sf = oval Or e 0%nat :: rest.

Lemma answer_frame : forall ta Or e mem glo n,
  alloc_writes ta -> alloc_answer ta Or e mem glo n ->
  forall z, ~ (48 <= z < 100) -> ~ (u32 (oval Or e 0%nat) <= z < u32 (oval Or e 0%nat) + 12) ->
    omem Or e z = mem z.
Proof.
  intros ta Or e mem glo n _ (O' & fuel' & s0 & tr0 & o0 & sf & Hrun & Em & _ & _ & (r' & rest' & Sst & Fr) & Hsf & Bm
                              & _ & rest & Bs) z H1 H2.
  rewrite Sst in Bs. injection Bs as Er _. subst r'.
  rewrite Bm, (Fr z H1 H2). reflexivity.
Qed.

Lemma call_alloc_answer : forall d Or al ta y n rest,
  trees al = Some ta -> 0 <= al -> alloc_writes ta ->
  cstk y = n :: rest ->
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem y -> cglo s0 = cglo y ->
     cloc s0 0 = n -> forall q z, In (q, z) tr0 -> ~ In q (wild ta)) ->
  call_line d Or al 1 1 y ->
  alloc_answer ta Or (cev y) (cmem y) (cglo y) n.
Proof.
  intros d Or al ta y n rest Hal Hal0 Haw Hy Htame [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & Eg & El) & Hsf & (Bm & Bg & Bv)).
    destruct d as [| d']; [destruct He0 |].
    cbn [exec_r] in He0. destruct He0 as (tree & Ht & Hrun0 & _). rewrite Hal in Ht. injection Ht as <-.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Hy in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    exists O', fuel', s0, tr0, o0, sf.
    split; [exact Hrun0 |]. split; [exact Em |]. split; [exact Eg |]. split; [exact L0 |].
    split; [rewrite <- Em; exact (Haw uo bo O' fuel' s0 tr0 o0 Hrun0 (Htame O' fuel' s0 tr0 o0 Hrun0 Em Eg L0) sf Hsf) |].
    split; [exact Hsf |]. split; [exact Bm |]. split; [exact Bg | exact (Bv eq_refl)].
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hal in Hn. discriminate Hn.
Qed.

Lemma call_alloc : forall d Or al ta y n rest,
  trees al = Some ta -> 0 <= al -> alloc_writes ta ->
  cstk y = n :: rest ->
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem y -> cglo s0 = cglo y ->
     cloc s0 0 = n -> forall q z, In (q, z) tr0 -> ~ In q (wild ta)) ->
  call_line d Or al 1 1 y ->
  forall z, ~ (48 <= z < 100) -> ~ (u32 (oval Or (cev y) 0%nat) <= z < u32 (oval Or (cev y) 0%nat) + 12) ->
    omem Or (cev y) z = cmem y z.
Proof.
  intros d Or al ta y n rest Hal Hal0 Haw Hy Htame [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & Eg & El) & Hsf & (Bm & _ & Bv)).
    destruct d as [| d']; [destruct He0 |].
    cbn [exec_r] in He0. destruct He0 as (tree & Ht & Hrun0 & _). rewrite Hal in Ht. injection Ht as <-.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Hy in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    pose proof (Htame O' fuel' s0 tr0 o0 Hrun0 Em Eg L0) as Tm.
    destruct (Haw uo bo O' fuel' s0 tr0 o0 Hrun0 Tm sf Hsf) as (r' & rest' & Sst & Fr).
    destruct (Bv eq_refl) as (rest'' & Bs). rewrite Sst in Bs. injection Bs as Er _. subst r'.
    intros z Hz1 Hz2. rewrite Bm. rewrite (Fr z Hz1 Hz2). rewrite Em. reflexivity.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hal in Hn. discriminate Hn.
Qed.

Lemma call_free : forall d Or dc y t rest,
  trees dc = Some free_tree -> 0 <= dc -> clz_means uo ->
  cstk y = t :: rest -> word (cmem y) (u32 t + 8) <= 65524 ->
  call_line d Or dc 1 0 y ->
  forall z, ~ (u32 t + 12 <= z < u32 t + 16) -> ~ (48 <= z < 100) -> omem Or (cev y) z = cmem y z.
Proof.
  intros d Or dc y t rest Hdc Hdc0 Hclz Hy Hcap [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & _ & El) & Hsf & (Bm & _ & _)).
    destruct d as [| d']; [destruct He0 |].
    cbn [exec_r] in He0. destruct He0 as (tree & Ht & Hrun0 & _). rewrite Hdc in Ht. injection Ht as <-.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Hy in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    assert (Hsm : forall y0, ~ In (free_large, y0) tr0).
    { apply (free_small_block_top uo bo O' fuel' s0 tr0 o0 Hclz); [| exact Hrun0].
      change (word (cmem s0) (u32 (cloc s0 0) + 8) <= 65524). rewrite L0, Em. exact Hcap. }
    intros z Hz1 Hz2.
    destruct (free_writes uo bo O' fuel' s0 tr0 o0 Hrun0 Hsm z ltac:(rewrite L0; exact Hz1) Hz2) as [_ Fz].
    rewrite Bm. rewrite (Fz sf Hsf). rewrite Em. reflexivity.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hdc in Hn. discriminate Hn.
Qed.

End HeapCalls.

Print Assumptions answer_frame.
Print Assumptions call_alloc_answer.
Print Assumptions call_alloc.
Print Assumptions call_free.
