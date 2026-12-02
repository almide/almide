(* GuardPartTrailCall.v -- A CALLER AND ITS CALLEE: a function that calls
   functions of GuardPartTrailRef.v's shape, handing them what it was handed
   itself (or constants), and what the module's own execution of it -- THROUGH
   the callees' executions -- ends in.

   GuardPartTrailRef.v's `own_ref_chain_more` is of ONE function's execution
   and has a condition on the state it is entered in: a premise. No theorem
   before this file said that a caller MEETS it. Here a caller's execution is
   followed event by event, and at each call of such a function the condition
   is DERIVED from what is carried along the caller's events; the callee's
   theorem is then applied to the callee's own execution (the one the caller's
   table of answers was made of), and what it says of its end is what the
   caller goes on with.

     calls_once        no two calls of the tree stand at one byte (computed).
     mfun_exec_ans     the module's own execution of a function is a run the
                       fifth rule speaks of (`exec_r`), UNDER A TABLE OF
                       ANSWERS THAT IS WHAT ITS CALLEES' OWN EXECUTIONS LEFT.
     own_ref_allocs    in a run of a tree of the shape `own_ref`, what a call
                       of the allocator left was left at a call by that tree.
     mine              what a call of the allocator left, asked `n` bytes: at
                       a call by the caller's tree before, or at a call BY THE
                       TREE OF A CALLED FUNCTION, in that function's own
                       execution at a call before.
     ownedc            what is carried along the caller's events.
     ownedc_call       THE STEP AT A CALL OF SUCH A FUNCTION: whatever theorem
                       says of the callee's own execution what
                       `own_ref_chain_more` says, the caller goes on.
     mine_upto         the fifth rule's frame theorem (GuardProv.v's
                       `frame_prov_upto`) with `SSized n` standing for `mine`
                       -- its own instance, because the instance
                       GuardProvClosed.v states (`alloc_before_sz`) speaks of
                       SOME run of the callee, and here it must be the
                       callee's own execution.
     own_call          THE SHAPE of the caller.
     own_call_chain    THE THEOREM.

   NOT SAID. Anything of a caller that hands a callee a block it allocated
   itself, or a value the analysis does not know (the shape asks a parameter
   of the caller or a constant at each named operand); of a callee of another
   shape than `own_ref` (so: of a callee that itself calls such a function --
   two levels, not more); of calls through the table; that the caller's OWN
   entry condition is met by whoever calls it (it is a premise again: this
   file moves the premise one function up, it does not remove it); that the
   execution ends; the allocator's premises and the count word's, at every
   call in both functions (premises). Everything GuardPartTrailRef.v does not
   say. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartModBack GuardPartModMono GuardPartHeap
  GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapSeq GuardPartInc GuardPartHeapWorld GuardPartReadOnly
  GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail GuardPartTrailWide GuardPartTrailRef.
From AlmideTrust Require GuardPartStrictGrow GuardPartResv.
Import ListNotations.
Open Scope Z_scope.

(* ══ NO TWO CALLS AT ONE BYTE ═══════════════════════════════════════════ *)

Fixpoint nodupn (l : list nat) : bool :=
  match l with
  | [] => true
  | a :: r => negb (existsb (Nat.eqb a) r) && nodupn r
  end.

Definition calls_once (t : list node) : bool :=
  nodupn (map (fun c : nat * Z * nat * nat => fst (fst (fst c))) (calls t)).

Lemma nodupn_one : forall (A : Type) (f : A -> nat) (l : list A), nodupn (map f l) = true ->
  forall a b, In a l -> In b l -> f a = f b -> a = b.
Proof.
  intros A f l. induction l as [|x r IH]; intros H a b Ha Hb E; [destruct Ha |].
  cbn [map nodupn] in H. apply andb_prop in H. destruct H as [Hx Hr]. apply negb_true_iff in Hx.
  assert (Hno : forall c, In c r -> f c <> f x).
  { intros c Hc Ec. apply not_true_iff_false in Hx. apply Hx. apply existsb_exists. exists (f c).
    split; [apply in_map; exact Hc | apply Nat.eqb_eq; symmetry; exact Ec]. }
  destruct Ha as [Ha | Ha]; destruct Hb as [Hb | Hb].
  - rewrite <- Ha, <- Hb. reflexivity.
  - exfalso. subst a. exact (Hno b Hb (eq_sym E)).
  - exfalso. subst b. exact (Hno a Ha E).
  - exact (IH Hr a b Ha Hb E).
Qed.

Lemma calls_once_one : forall t q x np nr x' np' nr', calls_once t = true ->
  In (q, x, np, nr) (calls t) -> In (q, x', np', nr') (calls t) -> x = x' /\ np = np' /\ nr = nr'.
Proof.
  intros t q x np nr x' np' nr' H H1 H2.
  pose proof (nodupn_one _ (fun c : nat * Z * nat * nat => fst (fst (fst c))) (calls t) H _ _ H1 H2 eq_refl) as E.
  injection E as E1 E2 E3. split; [exact E1 |]. split; [exact E2 | exact E3].
Qed.

(* ══ THE MODULE'S OWN EXECUTION, AND THE TABLE OF ANSWERS IT RUNS UNDER ══ *)

(* GuardPartModExec.v's `mfun_exec` gives SOME table of answers. This is the
   same run with what the table holds: at each call of a function that has a
   tree, what that function's own execution left on its stack. *)
Lemma mfun_exec_ans : forall uo bo wasm tbl Env Tgt d fuel path f s0 tr o sf tree,
  mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s0 = Some (tr, o) -> outst o sf ->
  tab (module_trees wasm) f = Some tree ->
  exists Or,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s0 tr o
    /\ forall q x np nr y tx, In (q, x, np, nr) (calls tree) -> In (q, y) tr -> 0 <= x ->
         tab (module_trees wasm) x = Some tx ->
         exists tr' o' sf',
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y)
             = Some (tr', o')
           /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
           /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0).
Proof.
  intros uo bo wasm tbl Env Tgt d fuel path f s0 tr o sf tree Em Hsf Et.
  pose proof (module_trees_nodup wasm f tree Et) as ND.
  cbn [mfun] in Em. rewrite Et in Em. injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  destruct (sim uo bo (Env path) Hd fuel tree s0 tr o sf ND Em Hsf (Env path)) as (Or & A & L & C).
  exists Or. split.
  - cbn [exec_r]. exists tree. split; [exact Et |].
    split; [apply L; intros k _; apply agree_refl |].
    intros q x np nr y Hc Hy.
    destruct (C q x np nr y Hy Hc) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
    split; [exact Hnp |].
    unfold Hd in Ha. cbv beta iota in Ha.
    destruct (0 <=? x) eqn:Ex.
    + apply Z.leb_le in Ex. destruct (tab (module_trees wasm) x) as [tx|] eqn:Etx.
      * left. split; [exact Ex |].
        unfold hand in Ha.
        destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x
                    (GuardPartModExec.frame np y)) as [[tr' o']|] eqn:Ef; [| discriminate Ha].
        destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
        destruct (nr <=? length (cstk sf'))%nat eqn:Enr; [| discriminate Ha]. injection Ha as <-.
        destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel
                    (cev y :: path) x (GuardPartModExec.frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
        exists O', fuel, (GuardPartModExec.frame np y), tr', o', sf'.
        split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
        -- unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
           intros i Hi. unfold floc.
           replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
             by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
           rewrite Nat2Z.id. reflexivity.
        -- unfold handed_back, take_ans in *. cbn [fst snd] in B1, B2, B3.
           split; [exact B1 |]. split; [exact B2 |].
           intros ->. apply Nat.leb_le in Enr. rewrite B3.
           destruct (cstk sf') as [|v rest]; [cbn [length] in Enr; lia |]. exists rest. reflexivity.
      * right. right. split; [exact Ex |]. split; [reflexivity |].
        injection Ha as <-. cbn [fst snd] in B2. exact B2.
    + apply Z.leb_gt in Ex. right. left. split; [exact Ex |].
      destruct (existsb (Z.eqb (Tgt path (cev y))) tbl) eqn:Et'; [| discriminate Ha].
      apply existsb_exists in Et'. destruct Et' as (t0 & Hin & Eq0). apply Z.eqb_eq in Eq0.
      unfold hand in Ha.
      destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) (Tgt path (cev y))
                  (GuardPartModExec.frame (np - 1) (with_stk y (tl (cstk y))))) as [[tr' o']|] eqn:Ef;
        [| discriminate Ha].
      destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
      destruct (nr <=? length (cstk sf'))%nat eqn:Enr; [| discriminate Ha]. injection Ha as <-.
      destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel
                  (cev y :: path) (Tgt path (cev y)) (GuardPartModExec.frame (np - 1) (with_stk y (tl (cstk y))))
                  tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
      exists (Tgt path (cev y)), O', fuel, (GuardPartModExec.frame (np - 1) (with_stk y (tl (cstk y)))), tr', o', sf'.
      split; [rewrite Eq0; exact Hin |]. split; [exact He' |].
      unfold GuardPartModExec.frame. cbn [cmem cglo with_stk]. split; [reflexivity |]. split; [reflexivity |].
      split; [exact (end_outst _ _ Ee) |].
      unfold take_ans in B1, B2. cbn [fst snd] in B1, B2. split; [exact B1 | exact B2].
  - intros q x np nr y tx Hc Hy H0 Tx.
    destruct (C q x np nr y Hy Hc) as (_ & a & Ha & (_ & _ & B3) & _).
    unfold Hd in Ha. cbv beta iota in Ha.
    assert (E0 : (0 <=? x) = true) by (apply Z.leb_le; exact H0).
    rewrite E0, Tx in Ha. unfold hand in Ha.
    destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y))
      as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (nr <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
    exists tr', o', sf'. split; [reflexivity |]. split; [exact Ee |]. split; [apply Nat.leb_le; exact E1 |].
    unfold take_ans in B3. cbn [fst snd] in B3. exact B3.
Qed.

(* ══ WHAT A RUN OF A TREE OF THE SHAPE `own_ref` LEAVES ═════════════════ *)

(* In a run of such a tree, a call of the allocator that left `v` (asked `n`)
   is a call BY THAT TREE: the allocator's tree holds no call that leaves a
   result, a function that only reads runs no call of the allocator, and the
   reference routine's call leaves no result. *)
Lemma own_ref_allocs : forall wasm al gl k ics ta tf want argw,
  tab (module_trees wasm) al = Some ta ->
  own_ref al gl (reads_upto (module_trees wasm) k) ics ta tf want argw = true ->
  forall uo bo tbl d f Or fuel s tr o n v,
    tab (module_trees wasm) f = Some tf ->
    alloc_in_sz uo bo (tab (module_trees wasm)) tbl al (S d) f Or fuel s tr o n v ->
    exists q y rest,
      In (q, al, 1%nat, 1%nat) (calls tf) /\ In (q, y) tr /\ v = oval Or (cev y) 0%nat /\ cstk y = n :: rest.
Proof.
  intros wasm al gl k ics ta tf want argw Ta Hown uo bo tbl d f Or fuel s tr o n v Tf Hai.
  unfold own_ref in Hown.
  apply andb_prop in Hown. destruct Hown as [Hown Hnal].
  apply andb_prop in Hown. destruct Hown as [Hown Hta].
  apply andb_prop in Hown. destruct Hown as [_ Hcalls].
  rewrite forallb_forall in Hcalls. rewrite forallb_forall in Hta.
  assert (Hnal' : ~ In al (reads_upto (module_trees wasm) k)).
  { intros Hi. apply negb_true_iff in Hnal. apply not_true_iff_false in Hnal. apply Hnal.
    apply existsb_exists. exists al. split; [exact Hi | apply Z.eqb_refl]. }
  cbn [alloc_in_sz] in Hai. destruct Hai as (tree & Ht & [H | H]).
  - rewrite Tf in Ht. injection Ht as <-. destruct H as (q & np & y & rest & Hq & Hy & Ev & Es).
    pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk. rewrite Z.eqb_refl in Hk.
    apply andb_prop in Hk. destruct Hk as [Enp _]. apply Nat.eqb_eq in Enp. subst np.
    exists q, y, rest. split; [exact Hq |]. split; [exact Hy |]. split; [exact Ev | exact Es].
  - exfalso. rewrite Tf in Ht. injection Ht as <-.
    destruct H as (q & x & np & y & O' & fuel' & s' & tr' & o' & sf & Hq & _ & _ & _ & _ & _ & Hx).
    pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
    destruct (Z.eq_dec x al) as [Ex | Ex].
    + subst x.
      destruct d as [|d']; [exact Hx |]. cbn [alloc_in_sz] in Hx.
      destruct Hx as (tree0 & Ht0 & Hy). rewrite Ta in Ht0. injection Ht0 as <-.
      destruct Hy as [Hy | Hy].
      * destruct Hy as (q1 & np1 & y1 & rest1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
      * destruct Hy as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
    + apply Z.eqb_neq in Ex. rewrite Ex in Hk.
      apply andb_prop in Hk. destruct Hk as [_ Hkk]. apply orb_prop in Hkk. destruct Hkk as [Hro | Hrf].
      * apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
        exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d x O' fuel' s' tr' o' n v Hz Hx).
      * apply andb_prop in Hrf. destruct Hrf as [Hrf _]. apply andb_prop in Hrf. destruct Hrf as [_ Enr].
        apply Nat.eqb_eq in Enr. discriminate Enr.
Qed.

(* ══ WHAT IS CARRIED ALONG THE CALLER'S EVENTS ══════════════════════════ *)

Section Call.

Variable wasm : list Z.
Variable al gl : Z.
Variable ta tg : list node.
Hypothesis Ta : tab (module_trees wasm) al = Some ta.
Hypothesis Hgl : first_gget ta = Some gl.
Hypothesis Hsh : alloc_shape (module_trees wasm) al = true.
Hypothesis NDg : NoDup (poss tg).
Hypothesis Once : calls_once tg = true.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Hypothesis Hclz : clz_means uo.

Variable B : Z.
Variable mem glo : Z -> Z.
Variable os : list obj.
Variable L0 : blk -> Prop.
Variable F0 : Z -> list Z.
Hypothesis W0 : world B L0 F0 mem (u32 (glo gl)) os.

Variable Or : orc.
Variable osA : list obj.
Variable memA : Z -> Z.

(* The caller runs at depth `S (S d)`: a function it calls at `S d`, the
   allocator that function calls at `d`. *)
Variable d : nat.
Variable fuel : nat.
Variable path : list nat.

(* The called functions whose own calls of the allocator are followed. *)
Variable fs : list Z.
Hypothesis Hfsal : ~ In al fs.

(* What a call of the allocator left, asked `n` bytes: at a call by the
   caller's tree among the events `pre`; or at a call by the tree of a
   function of `fs`, in THAT FUNCTION'S OWN EXECUTION at a call among the
   events `pre` (the allocator's own execution there ended with `v` on top). *)
Definition mine (pre : trace) (n v : Z) : Prop :=
  (exists q np y rest,
     In (q, al, np, 1%nat) (calls tg) /\ In (q, y) pre /\ cstk y = n :: rest /\ v = oval Or (cev y) 0%nat)
  \/ (exists q c np nr y tr' o' tc q1 y1 rest1 tr'' o'' sf'' rest'',
        In (q, c, np, nr) (calls tg) /\ In c fs /\ In (q, y) pre
        /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) c (GuardPartModExec.frame np y)
           = Some (tr', o')
        /\ tab (module_trees wasm) c = Some tc
        /\ In (q1, al, 1%nat, 1%nat) (calls tc) /\ In (q1, y1) tr' /\ cstk y1 = n :: rest1
        /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y1 :: cev y :: path) al
                (GuardPartModExec.frame 1 y1) = Some (tr'', o'')
        /\ end_state o'' = Some sf'' /\ cstk sf'' = v :: rest'').

(* One event more: what was left before, or at that event. *)
Lemma mine_app : forall pre q y n v, mine (pre ++ [(q, y)]) n v ->
  mine pre n v
  \/ (exists np rest, In (q, al, np, 1%nat) (calls tg) /\ cstk y = n :: rest /\ v = oval Or (cev y) 0%nat)
  \/ (exists c np nr tr' o' tc q1 y1 rest1 tr'' o'' sf'' rest'',
        In (q, c, np, nr) (calls tg) /\ In c fs
        /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) c (GuardPartModExec.frame np y)
           = Some (tr', o')
        /\ tab (module_trees wasm) c = Some tc
        /\ In (q1, al, 1%nat, 1%nat) (calls tc) /\ In (q1, y1) tr' /\ cstk y1 = n :: rest1
        /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y1 :: cev y :: path) al
                (GuardPartModExec.frame 1 y1) = Some (tr'', o'')
        /\ end_state o'' = Some sf'' /\ cstk sf'' = v :: rest'').
Proof.
  intros pre q y n v [H | H].
  - destruct H as (q0 & np & y0 & rest & Hq & Hin & Es & Ev).
    apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
    + left. left. exists q0, np, y0, rest. split; [exact Hq |]. split; [exact Hin |]. split; [exact Es | exact Ev].
    + injection E as <- <-. right. left. exists np, rest. split; [exact Hq |]. split; [exact Es | exact Ev].
  - destruct H as (q0 & c & np & nr & y0 & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest''
                   & Hq & Hc & Hin & Ef & Tc & Hq1 & Hy1 & Es1 & Ea & Ee & Esf).
    apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
    + left. right. exists q0, c, np, nr, y0, tr', o', tc, q1, y1, rest1, tr'', o'', sf'', rest''.
      split; [exact Hq |]. split; [exact Hc |]. split; [exact Hin |]. split; [exact Ef |]. split; [exact Tc |].
      split; [exact Hq1 |]. split; [exact Hy1 |]. split; [exact Es1 |]. split; [exact Ea |]. split; [exact Ee | exact Esf].
    + injection E as <- <-. right. right.
      exists c, np, nr, tr', o', tc, q1, y1, rest1, tr'', o'', sf'', rest''.
      split; [exact Hq |]. split; [exact Hc |]. split; [exact Ef |]. split; [exact Tc |].
      split; [exact Hq1 |]. split; [exact Hy1 |]. split; [exact Es1 |]. split; [exact Ea |]. split; [exact Ee | exact Esf].
Qed.

(* GuardPartTrailRef.v's `ownedr`, of `mine`: memory and the globals are a
   state of the chain; whatever `mine` holds of is the pointer (as an address)
   of a live object of the chain's list, of the capacity asked or more, at
   another address than every live object the function was entered with; and
   every live object the function was entered with has, at its own pointer, a
   live object of the list still, its capacity word what it was in the memory
   the function was entered with. *)
Definition ownedc (pre : trace) (a : mg) : Prop :=
  exists os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (fst a) (snd a) os1
    /\ (forall n v, mine pre n v ->
          (exists o, In o os1 /\ olive o = true /\ u32 (optr o) = u32 v
                     /\ u32 n <= word (fst a) (u32 (optr o) + 8))
          /\ forall o, In o osA -> olive o = true -> u32 (optr o) <> u32 v)
    /\ forall o, In o osA -> olive o = true ->
         exists o', In o' os1 /\ olive o' = true /\ optr o' = optr o
                    /\ word (fst a) (u32 (optr o) + 8) = word memA (u32 (optr o) + 8).

(* From one state of the chain to a next: the next list keeps every live
   object at an address that agrees, its capacity word as it was, and what
   stood at the pointer of an object of the entry list at that pointer; and
   whatever `mine` newly holds of is a live object of the next list, at
   another address than every live object of the list before. *)
Lemma ownedc_keep : forall pre m os1 pre' m' g' os1',
  (forall n v, mine pre n v ->
     (exists o, In o os1 /\ olive o = true /\ u32 (optr o) = u32 v /\ u32 n <= word m (u32 (optr o) + 8))
     /\ forall o, In o osA -> olive o = true -> u32 (optr o) <> u32 v) ->
  (forall o, In o osA -> olive o = true ->
     exists o', In o' os1 /\ olive o' = true /\ optr o' = optr o
                /\ word m (u32 (optr o) + 8) = word memA (u32 (optr o) + 8)) ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os m' g' os1' ->
  (forall o, In o os1 -> olive o = true ->
     exists o', In o' os1' /\ olive o' = true /\ u32 (optr o') = u32 (optr o)
                /\ word m' (u32 (optr o) + 8) = word m (u32 (optr o) + 8)) ->
  (forall o o', In o osA -> olive o = true -> In o' os1 -> olive o' = true -> optr o' = optr o ->
     exists o'', In o'' os1' /\ olive o'' = true /\ optr o'' = optr o) ->
  (forall n v, mine pre' n v ->
     mine pre n v
     \/ ((exists o, In o os1' /\ olive o = true /\ u32 (optr o) = u32 v /\ u32 n <= word m' (u32 (optr o) + 8))
         /\ forall o, In o os1 -> olive o = true -> u32 (optr o) <> u32 v)) ->
  ownedc pre' (m', g').
Proof.
  intros pre m os1 pre' m' g' os1' Hall Hkeep Hc' H1 H2 Hnew.
  exists os1'. cbn [fst snd]. split; [exact Hc' |]. split.
  - intros n v Hm. destruct (Hnew n v Hm) as [Hold | (Hobj & Hoff)].
    + destruct (Hall n v Hold) as ((o & Ho & Hv & Hp & Hw) & Hap). split; [| exact Hap].
      destruct (H1 o Ho Hv) as (o' & Ho' & Hv' & Hp' & Hw').
      exists o'. split; [exact Ho' |]. split; [exact Hv' |]. split; [rewrite Hp'; exact Hp |].
      rewrite Hp', Hw'. exact Hw.
    + split; [exact Hobj |]. intros o Ho Hv. destruct (Hkeep o Ho Hv) as (o' & Ho' & Hv' & Hp' & _).
      rewrite <- Hp'. exact (Hoff o' Ho' Hv').
  - intros o Ho Hv. destruct (Hkeep o Ho Hv) as (o' & Ho' & Hv' & Hp' & Hcw).
    destruct (H2 o o' Ho Hv Ho' Hv' Hp') as (o'' & Ho'' & Hv'' & Hp'').
    exists o''. split; [exact Ho'' |]. split; [exact Hv'' |]. split; [exact Hp'' |].
    rewrite <- Hcw. destruct (H1 o' Ho' Hv') as (_ & _ & _ & _ & Hw'). rewrite <- Hp'. exact Hw'.
Qed.

(* A live object of a list of the chain lies at or above the heap's base. *)
Lemma live_above : forall m g os1 o,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os m g os1 -> In o os1 -> olive o = true -> B <= u32 (optr o).
Proof.
  intros m g os1 o Hc Ho Hv.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct (obj_blk B L1 m o (Hos o Ho) Hv) as (co & Lo).
  pose proof Inv as (_ & _ & _ & Hib & _).
  destruct (Hib _ (or_introl Lo)) as (_ & Bo & _). cbn [fst snd] in Bo. exact Bo.
Qed.

(* One event more, at an instruction that is no call. *)
Lemma ownedc_stay : forall pre q y a, In q (ncalls tg) -> ownedc pre a -> ownedc (pre ++ [(q, y)]) a.
Proof.
  intros pre q y [m g] Hq (os1 & Hc & Hall & Hkeep). cbn [fst snd] in Hc, Hall, Hkeep.
  apply (ownedc_keep pre m os1 (pre ++ [(q, y)]) m g os1 Hall Hkeep Hc).
  - intros o Ho Hv. exists o. split; [exact Ho |]. split; [exact Hv |]. split; reflexivity.
  - intros o o' _ _ Ho' Hv' Hp'. exists o'. split; [exact Ho' |]. split; [exact Hv' | exact Hp'].
  - intros n v Hm. left. destruct (mine_app pre q y n v Hm) as [H | [H | H]]; [exact H | |]; exfalso.
    + destruct H as (np & rest & Hcl & _). exact (ncalls_apart tg NDg q al np 1%nat Hq Hcl).
    + destruct H as (c & np & nr & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest'' & Hcl & _).
      exact (ncalls_apart tg NDg q c np nr Hq Hcl).
Qed.

(* One event more, at a call that is none of the allocator and none of a
   function of `fs`, memory and the globals as they were. *)
Lemma ownedc_more : forall pre q y a,
  (forall np, ~ In (q, al, np, 1%nat) (calls tg)) ->
  (forall c np nr, In (q, c, np, nr) (calls tg) -> ~ In c fs) ->
  ownedc pre a -> ownedc (pre ++ [(q, y)]) a.
Proof.
  intros pre q y [m g] Hno Hnf (os1 & Hc & Hall & Hkeep). cbn [fst snd] in Hc, Hall, Hkeep.
  apply (ownedc_keep pre m os1 (pre ++ [(q, y)]) m g os1 Hall Hkeep Hc).
  - intros o Ho Hv. exists o. split; [exact Ho |]. split; [exact Hv |]. split; reflexivity.
  - intros o o' _ _ Ho' Hv' Hp'. exists o'. split; [exact Ho' |]. split; [exact Hv' | exact Hp'].
  - intros n v Hm. left. destruct (mine_app pre q y n v Hm) as [H | [H | H]]; [exact H | |]; exfalso.
    + destruct H as (np & rest & Hcl & _). exact (Hno np Hcl).
    + destruct H as (c & np & nr & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest'' & Hcl & Hin & _).
      exact (Hnf c np nr Hcl Hin).
Qed.

(* A `global.set` of a global other than the frontier's. *)
Lemma ownedc_gset : forall pre f q g y s',
  tab (module_trees wasm) f = Some tg -> In (q, QGSet g) (plains tg) -> g <> gl ->
  pstep1 uo bo (QGSet g) y = Some s' ->
  ownedc pre (mg_of y) -> ownedc pre (mg_of s').
Proof.
  intros pre f q g y s' Tf Hq Hg Hp (os1 & Hc & Hall & Hkeep).
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  cbn [pstep1] in Hp. destruct (cstk y) as [|a r]; [discriminate Hp |]. injection Hp as <-.
  exists os1. unfold mg_of. cbn [fst snd cmem cglo].
  split; [| split; [exact Hall | exact Hkeep]].
  apply (CFOff uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 (cmem y) (upd_loc (cglo y) g a) Hc).
  - unfold upd_loc. destruct (g =? gl) eqn:Eg; [apply Z.eqb_eq in Eg; contradiction | reflexivity].
  - intros g' Hn. unfold upd_loc. destruct (g =? g') eqn:Eg; [| reflexivity].
    apply Z.eqb_eq in Eg. subst g'. exfalso.
    unfold never_sets in Hn. rewrite forallb_forall in Hn.
    specialize (Hn (f, tg) (tab_in (module_trees wasm) f tg Tf)). cbn [snd] in Hn.
    unfold no_gset in Hn. rewrite forallb_forall in Hn. specialize (Hn (q, QGSet g) Hq).
    cbn [snd gsets] in Hn. rewrite Z.eqb_refl in Hn. discriminate Hn.
  - intros x _. reflexivity.
  - intros l bs x _ _. reflexivity.
Qed.

(* A CALL OF THE ALLOCATOR BY THE CALLER'S TREE. *)
Lemma ownedc_alloc : forall pre q y n rest sf r rest',
  ownedc pre (mg_of y) -> cstk y = n :: rest ->
  In (q, al, 1%nat, 1%nat) (calls tg) ->
  ends uo bo wasm tbl Env Tgt al (floc 1 [n]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  cstk sf = r :: rest' -> al_ok uo Env gl path (cev y) (cmem y) (cglo y) n ->
  oval Or (cev y) 0%nat = r ->
  ownedc (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y n rest sf r rest' (os1 & Hc & Hall & Hkeep) Ey Hq He Esf Hal Er.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct (alloc_left wasm al gl ta Ta Hgl Hsh uo bo tbl Env Tgt Hclz B L1 F1 (cmem y) (cglo y) path (cev y) n sf r
              rest' Inv He Esf Hal)
    as (c & Hc13 & Hn & Hoff & H100 & Hcap & Hfr).
  pose proof Inv as (HB0 & _ & _ & Hib & _).
  pose proof (bsz_range c Hc13) as Rc.
  apply (ownedc_keep pre (cmem y) os1 (pre ++ [(q, y)]) (cmem sf) (cglo sf)
           (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n))) :: os1) Hall Hkeep).
  - eapply CFAlloc; [exact Hc | exact Hsh | exact He | exact Esf | exact Hal].
  - intros o Ho Hv. exists o. split; [right; exact Ho |]. split; [exact Hv |]. split; [reflexivity |].
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    destruct (Hib _ (or_introl Lo)) as (Hco & Bo & _). cbn [fst snd] in Hco, Bo.
    pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    pose proof (bsz_range co Hco) as Rco.
    apply word_ext. intros x Hx. apply Hfr; lia.
  - intros o o' _ _ Ho' Hv' Hp'. exists o'. split; [right; exact Ho' |]. split; [exact Hv' | exact Hp'].
  - intros n1 v Hm. destruct (mine_app pre q y n1 v Hm) as [H | [H | H]]; [left; exact H | |].
    + destruct H as (np & rest0 & _ & Es & Ev). rewrite Ey in Es. injection Es as <- _. subst v. rewrite Er.
      right. split.
      * exists (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n)))). split; [left; reflexivity |].
        split; [reflexivity |]. cbn [optr]. split; [reflexivity |]. rewrite Hcap. lia.
      * intros o Ho Hv Heq.
        destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
        destruct (Hib _ (or_introl Lo)) as (Hco & _). cbn [fst snd] in Hco.
        pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
        pose proof (bsz_range co Hco) as Rco. lia.
    + exfalso.
      destruct H as (c0 & np & nr & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest'' & Hcl & Hin & _).
      destruct (calls_once_one tg q al 1%nat 1%nat c0 np nr Once Hq Hcl) as (E & _). subst c0. exact (Hfsal Hin).
Qed.

(* A STORE WITHIN THE BYTES ASKED of what `mine` holds of, past its header. *)
Lemma ownedc_store : forall pre q y s' op ofs w v a rest n0,
  ownedc pre (mg_of y) -> In q (ncalls tg) ->
  pstep1 uo bo (QStore op ofs) y = Some s' -> width op = Some w -> cstk y = v :: a :: rest ->
  12 <= ofs -> 0 <= n0 < 2147483648 -> ofs + w <= 12 + n0 ->
  mine pre n0 a ->
  ownedc (pre ++ [(q, y)]) (mg_of s').
Proof.
  intros pre q y s' op ofs w v a rest n0 (os1 & Hc & Hall & Hkeep) Hq Hp Ew Ey H12 Hn0 Hfit Hm.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (Hall n0 a Hm) as ((o & Ho & Hv & Hpo & Hwo) & Hap0).
  assert (Un : u32 n0 = n0) by (apply u32_id; unfold M32; lia).
  assert (Hw : wrange (QStore op ofs) (cstk y) = Some (u32 a + ofs, w)).
  { cbn [wrange]. rewrite Ey, Ew. reflexivity. }
  pose proof (write_step wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
                (u32 a + ofs) w Hc Hp Hw Ho Hv) as Kstep.
  assert (K1 : u32 (optr o) + 12 <= u32 a + ofs) by lia.
  assert (K2 : u32 a + ofs + w <= u32 (optr o) + 12 + word (cmem y) (u32 (optr o) + 8)) by lia.
  specialize (Kstep K1 K2).
  destruct (write_facts wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
              (u32 a + ofs) w Hc Hp Hw Ho Hv) as (_ & _ & Hout & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  (* the capacity word of every live object of the list is as it was *)
  assert (HsameAll : forall o1, In o1 os1 -> olive o1 = true ->
            word (cmem s') (u32 (optr o1) + 8) = word (cmem y) (u32 (optr o1) + 8)).
  { intros o1 Ho1 Hv1. apply word_ext. intros x Hx. apply Hout.
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    destruct (obj_blk B L1 (cmem y) o1 (Hos o1 Ho1) Hv1) as (c1 & L1o).
    pose proof Inv as (_ & _ & _ & Hib & Hdis & _ & _ & Hcapw).
    destruct (Hib _ (or_introl Lo)) as (Hco & _). destruct (Hib _ (or_introl L1o)) as (Hc1 & _).
    cbn [fst snd] in Hco, Hc1.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c1 Hc1) as Rc1.
    pose proof (Hcapw _ Lo) as Ecap. cbn [fst snd] in Ecap.
    destruct (Hdis _ _ (or_introl Lo) (or_introl L1o)) as [Eb | Ob].
    - injection Eb as E1 E2. lia.
    - unfold off, bend in Ob. cbn [fst snd] in Ob. lia. }
  unfold mg_of.
  apply (ownedc_keep pre (cmem y) os1 (pre ++ [(q, y)]) (cmem s') (cglo s') (OBlk (optr o) :: others (optr o) os1)
           Hall Hkeep Kstep).
  - intros o1 Ho1 Hv1. destruct (Z.eq_dec (u32 (optr o1)) (u32 (optr o))) as [Eq | Ne].
    + exists (OBlk (optr o)). split; [left; reflexivity |]. split; [reflexivity |]. cbn [optr].
      split; [symmetry; exact Eq | exact (HsameAll o1 Ho1 Hv1)].
    + exists o1. split.
      * right. unfold others. apply filter_In. split; [exact Ho1 |]. apply negb_true_iff. apply Z.eqb_neq. exact Ne.
      * split; [exact Hv1 |]. split; [reflexivity | exact (HsameAll o1 Ho1 Hv1)].
  - intros o0 o' Ho0 Hv0 Ho' Hv' Hp'. exists o'. split; [| split; [exact Hv' | exact Hp']].
    right. unfold others. apply filter_In. split; [exact Ho' |]. apply negb_true_iff. apply Z.eqb_neq.
    rewrite Hp', Hpo. exact (Hap0 o0 Ho0 Hv0).
  - intros n v0 Hm'. left. destruct (mine_app pre q y n v0 Hm') as [H | [H | H]]; [exact H | |]; exfalso.
    + destruct H as (np & rest0 & Hcl & _). exact (ncalls_apart tg NDg q al np 1%nat Hq Hcl).
    + destruct H as (c & np & nr & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest'' & Hcl & _).
      exact (ncalls_apart tg NDg q c np nr Hq Hcl).
Qed.

(* A CALL OF THE ROUTINE THAT TAKES A REFERENCE, ON THE POINTER OF A LIVE
   OBJECT OF THE ENTRY LIST: `CFInc`, the list as it was. *)
Lemma ownedc_inc : forall pre q y v rest sf ic o0,
  ownedc pre (mg_of y) -> cstk y = v :: rest ->
  (forall np, ~ In (q, al, np, 1%nat) (calls tg)) ->
  (forall c np nr, In (q, c, np, nr) (calls tg) -> ~ In c fs) ->
  inc_shape (module_trees wasm) ic = true ->
  ends uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  In o0 osA -> olive o0 = true -> optr o0 = v ->
  word (cmem y) (u32 v) < 4294967295 ->
  ownedc (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y v rest sf ic o0 (os1 & Hc & Hall & Hkeep) Ey Hno Hnf Hic He Ho0 Hv0 Ep Hmax.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & _).
  assert (Epv : optr o' = v) by (rewrite Hp'; exact Ep).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & Hcn & _ & Hos).
  destruct (obj_blk B L1 (cmem y) o' (Hos o' Ho') Hv') as (co & Lo).
  assert (E0 : floc 1 [v] 0 = v) by reflexivity.
  destruct (module_inc_heap wasm ic Hic) as (gi & _ & Inc).
  assert (Lv : L1 (u32 (floc 1 [v] 0), co)) by (rewrite E0, <- Epv; exact Lo).
  assert (Mv : word (cmem y) (u32 (floc 1 [v] 0)) < 4294967295) by (rewrite E0; exact Hmax).
  destruct (Inc uo bo tbl Env Tgt B L1 F1 co (u32 (cglo y gl)) (cev y :: path) (floc 1 [v]) (cmem y) (cglo y) 0%nat
              Inv Hcn Lv Mv)
    as (d0 & tr & o & s2 & Fu & HF & Hend & _ & _ & _ & Hfr & _).
  pose proof (ends_same uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat d0 Fu tr o s2
                He HF Hend) as E.
  subst s2.
  assert (HsameAll : forall o1, In o1 os1 -> olive o1 = true ->
            word (cmem sf) (u32 (optr o1) + 8) = word (cmem y) (u32 (optr o1) + 8)).
  { intros o1 Ho1 Hv1.
    destruct (obj_blk B L1 (cmem y) o1 (Hos o1 Ho1) Hv1) as (c1 & L1o).
    pose proof Inv as (_ & _ & _ & Hib & Hdis & _).
    destruct (Hib _ (or_introl Lo)) as (Hco & _). destruct (Hib _ (or_introl L1o)) as (Hc1 & _).
    cbn [fst snd] in Hco, Hc1.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c1 Hc1) as Rc1.
    apply word_ext. intros x Hx. apply Hfr. rewrite E0.
    destruct (Hdis _ _ (or_introl Lo) (or_introl L1o)) as [Eb | Ob].
    - injection Eb as E1 E2. rewrite Epv in E1. lia.
    - unfold off, bend in Ob. cbn [fst snd] in Ob. rewrite Epv in Ob. lia. }
  apply (ownedc_keep pre (cmem y) os1 (pre ++ [(q, y)]) (cmem sf) (cglo sf) os1 Hall Hkeep).
  - apply (CFInc uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 ic (cev y :: path) (floc 1 [v]) 0%nat
             sf o' Hc Hic Ho' Hv').
    + rewrite E0. symmetry. exact Epv.
    + rewrite Epv. exact Hmax.
    + exact He.
  - intros o1 Ho1 Hv1. exists o1. split; [exact Ho1 |]. split; [exact Hv1 |].
    split; [reflexivity | exact (HsameAll o1 Ho1 Hv1)].
  - intros o1 o2 _ _ Ho2 Hv2 Hp2. exists o2. split; [exact Ho2 |]. split; [exact Hv2 | exact Hp2].
  - intros n v0 Hm. left. destruct (mine_app pre q y n v0 Hm) as [H | [H | H]]; [exact H | |]; exfalso.
    + destruct H as (np & rest0 & Hcl & _). exact (Hno np Hcl).
    + destruct H as (c & np & nr & tr' & o'' & tc & q1 & y1 & rest1 & tr'' & o''' & sf'' & rest'' & Hcl & Hin & _).
      exact (Hnf c np nr Hcl Hin).
Qed.

(* THE SAME ROUTINE ON A POINTER UNDER THE FLOOR IT TESTS: `CFIncS`, nothing
   written. *)
Lemma ownedc_incs : forall pre q y v rest sf ic gi,
  ownedc pre (mg_of y) -> cstk y = v :: rest ->
  (forall np, ~ In (q, al, np, 1%nat) (calls tg)) ->
  (forall c np nr, In (q, c, np, nr) (calls tg) -> ~ In c fs) ->
  inc_shape (module_trees wasm) ic = true ->
  GuardPartStrictGrow.floor_of wasm ic gi -> never_sets (module_trees wasm) gi = true ->
  GuardPartResv.rv_below glo gi v = true ->
  ends uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  ownedc (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y v rest sf ic gi (os1 & Hc & Hall & Hkeep) Ey Hno Hnf Hic Hfl Hns Hbel He.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  assert (E0 : floc 1 [v] 0 = v) by reflexivity.
  destruct (module_inc_runs wasm ic Hic) as (gi' & Hfl' & Runs).
  pose proof (GuardPartStrictGrow.floor_one wasm ic gi gi' Hfl Hfl') as Egf. subst gi'.
  destruct (Runs uo bo tbl Env Tgt (cev y :: path) (floc 1 [v]) (cmem y) (cglo y) 0%nat)
    as (d0 & tr & o & s2 & Fu & HF & Hend & _ & Em).
  pose proof (ends_same uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat d0 Fu tr o s2
                He HF Hend) as E.
  subst s2.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gi Hns mem glo os (cmem y) (cglo y) os1 Hc) as Egl.
  assert (Emem : cmem sf = cmem y).
  { rewrite Em, E0. unfold inc_end. rewrite (proj1 (floor_same glo (cglo y) gi Egl) v), Hbel. reflexivity. }
  apply (ownedc_keep pre (cmem y) os1 (pre ++ [(q, y)]) (cmem sf) (cglo sf) os1 Hall Hkeep).
  - apply (calls_inc_static uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 ic gi (cev y :: path)
             (floc 1 [v]) 0%nat sf Hc Hic Hfl Hns); [rewrite E0; exact Hbel | exact He].
  - intros o1 Ho1 Hv1. exists o1. split; [exact Ho1 |]. split; [exact Hv1 |].
    split; [reflexivity | rewrite Emem; reflexivity].
  - intros o1 o2 _ _ Ho2 Hv2 Hp2. exists o2. split; [exact Ho2 |]. split; [exact Hv2 | exact Hp2].
  - intros n v0 Hm. left. destruct (mine_app pre q y n v0 Hm) as [H | [H | H]]; [exact H | |]; exfalso.
    + destruct H as (np & rest0 & Hcl & _). exact (Hno np Hcl).
    + destruct H as (c & np & nr & tr' & o'' & tc & q1 & y1 & rest1 & tr'' & o''' & sf'' & rest'' & Hcl & Hin & _).
      exact (Hnf c np nr Hcl Hin).
Qed.

(* THE STEP AT A CALL OF A FUNCTION OF `fs`. Whatever says of the callee's own
   execution -- entered at a state of the chain whose list holds, at the
   pointer of each live object the caller was entered with, a live object --
   that it ends at a state of the chain; that every live object of the list
   it was entered with is at its pointer a live object after, its capacity
   word as it was; and that what the allocator answered at each call by the
   callee's tree is a live object after, of the capacity asked or more, at
   another address than every live object before: the caller goes on. *)
Lemma ownedc_call : forall pre q y c np nr tr' o' sf' tc,
  ownedc pre (mg_of y) ->
  In (q, c, np, nr) (calls tg) -> In c fs ->
  mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) c (GuardPartModExec.frame np y)
    = Some (tr', o') ->
  tab (module_trees wasm) c = Some tc ->
  (forall os1,
     calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 ->
     (forall o, In o osA -> olive o = true -> exists o1, In o1 os1 /\ olive o1 = true /\ optr o1 = optr o) ->
     exists os2,
       calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem sf') (cglo sf') os2
       /\ (forall o0, In o0 os1 -> olive o0 = true ->
             exists o2, In o2 os2 /\ olive o2 = true /\ optr o2 = optr o0
                        /\ word (cmem sf') (u32 (optr o0) + 8) = word (cmem y) (u32 (optr o0) + 8))
       /\ forall q1 np1 y1 n0 rest1 tr'' o'' sf'' r rest'',
            In (q1, al, np1, 1%nat) (calls tc) -> In (q1, y1) tr' -> cstk y1 = n0 :: rest1 ->
            mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y1 :: cev y :: path) al
                 (GuardPartModExec.frame 1 y1) = Some (tr'', o'') ->
            end_state o'' = Some sf'' -> cstk sf'' = r :: rest'' ->
            (exists o1, In o1 os2 /\ olive o1 = true /\ u32 (optr o1) = u32 r
                        /\ u32 n0 <= word (cmem sf') (u32 (optr o1) + 8))
            /\ forall o0, In o0 os1 -> olive o0 = true -> u32 (optr o0) <> u32 r) ->
  ownedc (pre ++ [(q, y)]) (cmem sf', cglo sf').
Proof.
  intros pre q y c np nr tr' o' sf' tc (os1 & Hc & Hall & Hkeep) Hq Hin Ef Tc Hcallee.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  assert (Hk1 : forall o, In o osA -> olive o = true -> exists o1, In o1 os1 /\ olive o1 = true /\ optr o1 = optr o).
  { intros o Ho Hv. destruct (Hkeep o Ho Hv) as (o1 & Ho1 & Hv1 & Hp1 & _).
    exists o1. split; [exact Ho1 |]. split; [exact Hv1 | exact Hp1]. }
  destruct (Hcallee os1 Hc Hk1) as (os2 & Hc2 & Hkeep2 & Hfin).
  apply (ownedc_keep pre (cmem y) os1 (pre ++ [(q, y)]) (cmem sf') (cglo sf') os2 Hall Hkeep Hc2).
  - intros o Ho Hv. destruct (Hkeep2 o Ho Hv) as (o2 & Ho2 & Hv2 & Hp2 & Hw2).
    exists o2. split; [exact Ho2 |]. split; [exact Hv2 |]. split; [rewrite Hp2; reflexivity | exact Hw2].
  - intros o o1 _ _ Ho1 Hv1 Hp1. destruct (Hkeep2 o1 Ho1 Hv1) as (o2 & Ho2 & Hv2 & Hp2 & _).
    exists o2. split; [exact Ho2 |]. split; [exact Hv2 |]. rewrite Hp2. exact Hp1.
  - intros n v Hm. destruct (mine_app pre q y n v Hm) as [H | [H | H]]; [left; exact H | |].
    + exfalso. destruct H as (np0 & rest0 & Hcl & _).
      destruct (calls_once_one tg q al np0 1%nat c np nr Once Hcl Hq) as (E & _). subst c. exact (Hfsal Hin).
    + destruct H as (c0 & np0 & nr0 & tr1 & o1 & tc0 & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest''
                     & Hcl & _ & Ef0 & Tc0 & Hq1 & Hy1 & Es1 & Ea & Ee & Esf).
      destruct (calls_once_one tg q c np nr c0 np0 nr0 Once Hq Hcl) as (E1 & E2 & E3). subst c0 np0 nr0.
      rewrite Ef in Ef0. injection Ef0 as <- <-. rewrite Tc in Tc0. injection Tc0 as <-.
      right. exact (Hfin q1 1%nat y1 n rest1 tr'' o'' sf'' v rest'' Hq1 Hy1 Es1 Ea Ee Esf).
Qed.

(* ══ THE FIFTH RULE'S FRAME THEOREM, `SSized n` STANDING FOR `mine` ═════ *)

(* Of the caller's run under its table of answers `Or`, every call of it
   answered by the callee's own execution: a description `note` accepted
   where a state `x` the run has come to stands holds of `x`, `SSized n`
   standing for `mine` of the events before `x`. Asked of the calls that leave
   one result: one of a function not of `fs` runs no call of the allocator;
   one of a function of `fs` runs only its own tree's. *)
Lemma mine_upto : forall K Sm s tr o,
  tsums_ok (tab (module_trees wasm)) al K Sm = true ->
  run uo bo Or fuel tg s = (tr, o) ->
  (forall q c np, In (q, c, np, 1%nat) (calls tg) -> c <> al -> ~ In c fs ->
     forall d' O' fuel' s' tr' o' n v,
       ~ alloc_in_sz uo bo (tab (module_trees wasm)) tbl al d' c O' fuel' s' tr' o' n v) ->
  (forall q c np, In (q, c, np, 1%nat) (calls tg) -> In c fs ->
     exists tc, tab (module_trees wasm) c = Some tc
       /\ forall d' O' fuel' s' tr' o' n v,
            alloc_in_sz uo bo (tab (module_trees wasm)) tbl al (S d') c O' fuel' s' tr' o' n v ->
            exists q1 y1 rest1,
              In (q1, al, 1%nat, 1%nat) (calls tc) /\ In (q1, y1) tr' /\ v = oval O' (cev y1) 0%nat
              /\ cstk y1 = n :: rest1) ->
  (forall q x np nr y, In (q, x, np, nr) (calls tg) -> In (q, y) tr -> x <> al ->
     exists tx tr' o' sf',
       tab (module_trees wasm) x = Some tx
       /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) x (GuardPartModExec.frame np y)
          = Some (tr', o')
       /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
       /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)) ->
  forall (note : node -> ast -> option (list fact)), (forall n ls a, note n (mkA ls (astk a)) = note n a) ->
  forall n R, seqa (an1 al (sm_of Sm) K note) tg (init n) = Some R ->
  forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
  exists nd a, npos nd = p /\ note nd a <> None /\ GuardProv.sim (cloc s) (fun _ => True) (mine t1) a x.
Proof.
  intros K Sm s tr o Hs Rr Hnone Hfs Hcall note Hnote n R Ha t1 p x t2 Etr.
  destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
  apply (frame_prov_upto (cloc s) (fun _ => True) (mine t1) uo bo Or al (sm_of Sm) K note Hnote tg n R fuel s tr o t1 p x
           t2 Ha (fun i => eq_refl) Rr Etr).
  intros q c np y Hq Hy Hlt. unfold call_ok.
  destruct (c =? al) eqn:Ex.
  - apply Z.eqb_eq in Ex. subst c. split; [exact I |].
    intros n0 rest Hstk. left. exists q, np, y, rest.
    split; [exact Hq |]. split; [exact Hy |]. split; [exact Hstk | reflexivity].
  - destruct (sm_of Sm c) as [l|] eqn:Es; [| exact I].
    apply Z.eqb_neq in Ex.
    destruct (tsums_ok_sound (tab (module_trees wasm)) al K Sm Hs c l Es Ex) as (Hx0 & treex & nx & Rx & Htx & Hax & Hex).
    assert (Hy' : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
    destruct (Hcall q c np 1%nat y Hq Hy' Ex) as (tx & tr' & o' & sf' & Tx & Ef & Ee & Hlen & B3).
    rewrite Htx in Tx. injection Tx as <-.
    destruct (mfun_exec_ans uo bo wasm tbl Env Tgt d fuel (cev y :: path) c (GuardPartModExec.frame np y) tr' o' sf'
                treex Ef (end_outst _ _ Ee) Htx) as (Oc & Exc & Hans).
    destruct (prov_exec uo bo (tab (module_trees wasm)) tbl al (sm_of Sm) K
                (tsums_ok_sound (tab (module_trees wasm)) al K Sm Hs)
                (S d) c Oc fuel (GuardPartModExec.frame np y) tr' o' Exc note_none (fun _ _ _ => eq_refl)
                treex nx Rx Htx Hax) as [_ Hret].
    assert (Ev : oval Or (cev y) 0%nat = nth 0 (cstk sf') 0) by (rewrite B3; reflexivity).
    destruct (cstk sf') as [|v0 rest0] eqn:Esf; [cbn [length] in Hlen; lia |].
    cbn [nth] in Ev.
    destruct (Hret l sf' v0 rest0 (end_outst _ _ Ee) Hex Esf) as (r & Hr & Hv).
    rewrite Ev.
    exists r. split; [exact Hr |]. destruct r as [|j|c0|n0]; cbn [is_src] in Hv; cbn [src_ok].
    + exact I.
    + intro Hj. rewrite Hv. unfold GuardPartModExec.frame. cbn [cloc]. unfold floc.
      replace ((0 <=? Z.of_nat j) && (Z.of_nat j <? Z.of_nat np)) with true
        by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
      rewrite Nat2Z.id. reflexivity.
    + exact Hv.
    + (* what a call of the allocator in the callee's run left *)
      destruct (in_dec Z.eq_dec c fs) as [Hin | Hout].
      * destruct (Hfs q c np Hq Hin) as (tc & Tc & Hown).
        rewrite Htx in Tc. injection Tc as <-.
        destruct (Hown d Oc fuel (GuardPartModExec.frame np y) tr' o' n0 v0 Hv)
          as (q1 & y1 & rest1 & Hq1 & Hy1 & Ev1 & Es1).
        destruct (Hans q1 al 1%nat 1%nat y1 ta Hq1 Hy1 H0al Ta) as (tr'' & o'' & sf'' & Ef'' & Ee'' & Hlen'' & B3'').
        assert (Ev2 : v0 = nth 0 (cstk sf'') 0) by (rewrite Ev1, B3''; reflexivity).
        destruct (cstk sf'') as [|v1 rest1'] eqn:Esf''; [cbn [length] in Hlen''; lia |].
        cbn [nth] in Ev2.
        right. exists q, c, np, 1%nat, y, tr', o', treex, q1, y1, rest1, tr'', o'', sf'', rest1'.
        split; [exact Hq |]. split; [exact Hin |]. split; [exact Hy |]. split; [exact Ef |]. split; [exact Htx |].
        split; [exact Hq1 |]. split; [exact Hy1 |]. split; [exact Es1 |]. split; [exact Ef'' |].
        split; [exact Ee'' |]. rewrite Ev2. exact Esf''.
      * exfalso. exact (Hnone q c np Hq Ex Hout (S d) Oc fuel (GuardPartModExec.frame np y) tr' o' n0 v0 Hv).
Qed.

End Call.

(* ══ THE SHAPE OF THE CALLER ════════════════════════════════════════════ *)

(* There is a source, and every source is a parameter or a constant. *)
Definition pc_all (l : list src) : bool :=
  match l with [] => false | _ :: _ => true end
  && forallb (fun r => match r with SParam _ => true | SConst _ => true | _ => false end) l.

Lemma pc_all_in : forall l, pc_all l = true -> forall r, In r l ->
  (exists i, r = SParam i) \/ (exists c, r = SConst c).
Proof.
  intros l H r Hr. unfold pc_all in H. apply andb_prop in H. destruct H as [_ H].
  rewrite forallb_forall in H. specialize (H r Hr). destruct r as [|i|c|n]; try discriminate H.
  - left. exists i. reflexivity.
  - right. exists c. reflexivity.
Qed.

(* At byte `q` the list gives operand `k` from the top such sources. *)
Definition opnd_at (argw : list (Z * nat * list src)) (q k : nat) : bool :=
  existsb (fun e => (fst (fst e) =? Z.of_nat q) && Nat.eqb (snd (fst e)) k && pc_all (snd e)) argw.

Lemma opnd_at_in : forall argw q k, opnd_at argw q k = true ->
  exists l, In (Z.of_nat q, k, l) argw /\ pc_all l = true.
Proof.
  intros argw q k H. unfold opnd_at in H. apply existsb_exists in H. destruct H as ([[p k0] l] & Hin & Hc).
  cbn [fst snd] in Hc. apply andb_prop in Hc. destruct Hc as [Hc Hpa]. apply andb_prop in Hc. destruct Hc as [Hp Hk].
  apply Z.eqb_eq in Hp. apply Nat.eqb_eq in Hk. subst p k0. exists l. split; [exact Hin | exact Hpa].
Qed.

(* The parameters a callee's list names: those its entry condition speaks of. *)
Definition names_of (argw : list (Z * nat * list src)) : list nat :=
  flat_map (fun e : Z * nat * list src =>
              if Nat.eqb (snd (fst e)) 0
              then flat_map (fun r => match r with SParam i => [i] | _ => [] end) (snd e)
              else []) argw.

Lemma names_of_in : forall argw q l i, In (q, 0%nat, l) argw -> In (SParam i) l -> In i (names_of argw).
Proof.
  intros argw q l i Hl Hi. unfold names_of. apply in_flat_map. exists (q, 0%nat, l). split; [exact Hl |].
  cbn [fst snd Nat.eqb]. apply in_flat_map. exists (SParam i). split; [exact Hi | left; reflexivity].
Qed.

(* A called function and the list of its reference routine's operands: it is
   listed in the module's statement, the fifth rule's analysis of it goes
   through with that list, and its tree is of the shape `own_ref` with it. *)
Definition callee_ok (MT : list (Z * list node)) (al gl : Z) (ro ics : list Z) (ta : list node) (K : nat)
  (Sm : list entry) (asks : list ask) (e : Z * list (Z * nat * list src)) : bool :=
  match List.find (fun a : ask => fst (fst a) =? fst e) asks, tab MT (fst e) with
  | Some a, Some tc =>
      targs_ok (tab MT) al K Sm (fst e) (snd (fst a)) (snd e) && own_ref al gl ro ics ta tc (snd a) (snd e)
  | _, _ => false
  end.

Lemma callee_ok_sound : forall MT al gl ro ics ta K Sm asks c aw,
  callee_ok MT al gl ro ics ta K Sm asks (c, aw) = true ->
  exists nf wantf tc,
    In (c, nf, wantf) asks /\ tab MT c = Some tc
    /\ targs_ok (tab MT) al K Sm c nf aw = true /\ own_ref al gl ro ics ta tc wantf aw = true.
Proof.
  intros MT al gl ro ics ta K Sm asks c aw H. unfold callee_ok in H. cbn [fst snd] in H.
  destruct (List.find (fun a : ask => fst (fst a) =? c) asks) as [a|] eqn:Ef; [| discriminate H].
  destruct (tab MT c) as [tc|] eqn:Tc; [| discriminate H].
  apply andb_prop in H. destruct H as [H1 H2].
  apply find_some in Ef. destruct Ef as [Hin Ec]. apply Z.eqb_eq in Ec.
  destruct a as [[c0 nf] wantf]. cbn [fst snd] in Hin, Ec, H1, H2. subst c0.
  exists nf, wantf, tc. split; [exact Hin |]. split; [reflexivity |]. split; [exact H1 | exact H2].
Qed.

(* What a named operand may be: the pointer of a live object of a list, or a
   pointer under the floor of every routine of `ics` -- a global no body of
   the module sets, read of the globals the chain started with. *)
Definition okv (wasm : list Z) (ics : list Z) (glo : Z -> Z) (os1 : list obj) (v : Z) : Prop :=
  (exists o0, In o0 os1 /\ olive o0 = true /\ optr o0 = v)
  \/ (forall x, In x ics ->
        exists gi, GuardPartStrictGrow.floor_of wasm x gi /\ never_sets (module_trees wasm) gi = true
                   /\ GuardPartResv.rv_below glo gi v = true).

(* THE SHAPE. GuardPartTrailRef.v's `own_ref` (the reference routine's operand
   a parameter OR A CONSTANT), no two calls at one byte, and a call, by
   index, of a function of `fs` -- with whatever operands and results --
   where the list `argw` gives EVERY OPERAND THE CALLEE'S ENTRY CONDITION
   NAMES (`fs`: per function, its parameters so named) sources that are all
   parameters of the caller or constants. *)
Definition own_call (al gl : Z) (ro ics : list Z) (fs : list (Z * list nat)) (ta tg : list node)
  (want argw : list (Z * nat * list src)) : bool :=
  negb (lone_grow tg)
  && calls_once tg
  && forallb (fun qi => match snd qi with
                        | QGSet g => negb (g =? gl)
                        | _ => own_store want qi
                        end) (plains tg)
  && forallb (fun c : nat * Z * nat * nat =>
                if snd (fst (fst c)) =? al
                then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                else (0 <=? snd (fst (fst c)))
                     && match List.find (fun e : Z * list nat => fst e =? snd (fst (fst c))) fs with
                        | Some e =>
                            forallb (fun i => (i <? snd (fst c))%nat
                                              && opnd_at argw (fst (fst (fst c))) (snd (fst c) - 1 - i)) (snd e)
                        | None =>
                            existsb (Z.eqb (snd (fst (fst c)))) ro
                            || (existsb (Z.eqb (snd (fst (fst c)))) ics && Nat.eqb (snd (fst c)) 1
                                && Nat.eqb (snd c) 0 && opnd_at argw (fst (fst (fst c))) 0)
                        end)
             (calls tg)
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)
  && negb (existsb (Z.eqb al) ro)
  && negb (existsb (fun e : Z * list nat => fst e =? al) fs).

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

(* A function `g` of a module the kernel accepted the fifth rule's statement
   for, whose tree is `own_call` with the called functions `fsd` (each with
   the list of its reference routine's operands, each `callee_ok`) and a
   list `argw` the fifth rule's analysis of `g` goes through with.

   THE MODULE'S OWN EXECUTION OF `g`, entered at a state of the chain and
   ended in a state -- under the allocator's premises and the count word's at
   each call in `g`'s tree and in each called function's, with every floor at
   or under the heap's base, and under `g`'s OWN ENTRY CONDITION: every
   parameter and every constant `argw` names is the pointer of a live object
   of the list `g` was entered with, or a pointer under the floor -- ENDS AT
   A STATE OF THE CHAIN, and every live object of the list it was entered
   with has, at its own pointer, a live object of the list it ends with, its
   capacity word what it was.

   No premise speaks of the state a called function is entered in: at each
   call that condition is derived, and the called function's own execution is
   a stretch of the chain by `own_ref_chain_more`. *)
Theorem own_call_chain : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall g n want, In (g, n, want) asks ->
  forall ta gl tg k ics argw fsd,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) g = Some tg ->
    forallb (inc_shape (module_trees wasm)) ics = true ->
    targs_ok (tab (module_trees wasm)) al K Sm g n argw = true ->
    forallb (callee_ok (module_trees wasm) al gl (reads_upto (module_trees wasm) k) ics ta K Sm asks) fsd = true ->
    own_call al gl (reads_upto (module_trees wasm) k) ics
             (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e))) fsd) ta tg want argw = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall d fuel path s tr o sf os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S (S d)) fuel path g s = Some (tr, o) -> outst o sf ->
    (* the allocator's premises, at each call of it by this tree and by a called function's tree *)
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tg) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_ok uo Env gl path (cev y) (cmem y) (cglo y) n0) ->
    (forall q c np nr y tr' o' tc q1 np1 y1 n0 rest,
       In (q, c, np, nr) (calls tg) -> In c (map fst fsd) -> In (q, y) tr ->
       mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) c (GuardPartModExec.frame np y)
         = Some (tr', o') ->
       tab (module_trees wasm) c = Some tc ->
       In (q1, al, np1, 1%nat) (calls tc) -> In (q1, y1) tr' -> cstk y1 = n0 :: rest ->
       al_ok uo Env gl (cev y :: path) (cev y1) (cmem y1) (cglo y1) n0) ->
    (* every reference routine's floor is at or under the heap's base *)
    (forall x gi, In x ics -> GuardPartStrictGrow.floor_of wasm x gi -> u32 (glo gi) <= B) ->
    (* THE ENTRY CONDITION *)
    (forall q j l i, In (q, j, l) argw -> In (SParam i) l -> okv wasm ics glo os1 (cloc s (Z.of_nat i))) ->
    (forall q j l c, In (q, j, l) argw -> In (SConst c) l -> okv wasm ics glo os1 c) ->
    (* the count word, at each call of a reference routine on a pointer not under its floor *)
    (forall q x y v rest, In (q, x, 1%nat, 0%nat) (calls tg) -> In x ics -> In (q, y) tr -> cstk y = v :: rest ->
       (forall gi, GuardPartStrictGrow.floor_of wasm x gi -> GuardPartResv.rv_below glo gi v = false) ->
       word (cmem y) (u32 v) < 4294967295) ->
    (forall q c np nr y tr' o' tc q1 x1 y1 v rest,
       In (q, c, np, nr) (calls tg) -> In c (map fst fsd) -> In (q, y) tr ->
       mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) c (GuardPartModExec.frame np y)
         = Some (tr', o') ->
       tab (module_trees wasm) c = Some tc ->
       In (q1, x1, 1%nat, 0%nat) (calls tc) -> In x1 ics -> In (q1, y1) tr' -> cstk y1 = v :: rest ->
       (forall gi, GuardPartStrictGrow.floor_of wasm x1 gi -> GuardPartResv.rv_below glo gi v = false) ->
       word (cmem y1) (u32 v) < 4294967295) ->
    exists os2, calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem sf) (cglo sf) os2
      /\ forall o0, In o0 os1 -> olive o0 = true ->
           exists o', In o' os2 /\ olive o' = true /\ optr o' = optr o0
                      /\ word (cmem sf) (u32 (optr o0) + 8) = word (cmem s) (u32 (optr o0) + 8).
Proof.
  intros wasm al K hp Sm asks Hm g n want Hin ta gl tg k ics argw fsd Ta Hgl Hsh Tg HicsB Hargs HfsdB Hown
         uo bo tbl Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hroomc Hfloor
         Hentry Hconst Hcount Hcountc.
  set (fs := map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e))) fsd) in *.
  set (fids := map fst fsd) in *.
  (* the shape *)
  unfold own_call in Hown.
  apply andb_prop in Hown. destruct Hown as [Hown Hfsal].
  apply andb_prop in Hown. destruct Hown as [Hown Hnal].
  apply andb_prop in Hown. destruct Hown as [Hown Hta].
  apply andb_prop in Hown. destruct Hown as [Hown Hcalls].
  apply andb_prop in Hown. destruct Hown as [Hown Hplains].
  apply andb_prop in Hown. destruct Hown as [Hgrow Honce].
  apply negb_true_iff in Hgrow. rewrite lone_grow_is in Hgrow.
  rewrite forallb_forall in Hplains. rewrite forallb_forall in Hcalls. rewrite forallb_forall in Hta.
  pose proof HicsB as Hics. rewrite forallb_forall in Hics.
  pose proof HfsdB as Hfsd. rewrite forallb_forall in Hfsd.
  assert (Hnal' : ~ In al (reads_upto (module_trees wasm) k)).
  { intros Hi. apply negb_true_iff in Hnal. apply not_true_iff_false in Hnal. apply Hnal.
    apply existsb_exists. exists al. split; [exact Hi | apply Z.eqb_refl]. }
  assert (Hfsal' : ~ In al fids).
  { intros Hi. apply negb_true_iff in Hfsal. apply not_true_iff_false in Hfsal. apply Hfsal.
    unfold fids in Hi. apply in_map_iff in Hi. destruct Hi as (e & Ee & He). apply existsb_exists.
    exists (fst e, names_of (snd e)). split.
    - unfold fs. apply in_map_iff. exists e. split; [reflexivity | exact He].
    - cbn [fst]. rewrite Ee. apply Z.eqb_refl. }
  (* the called functions *)
  assert (Hcallee : forall c, In c fids ->
            exists aw nf wantf tc,
              In (c, aw) fsd /\ In (c, nf, wantf) asks /\ tab (module_trees wasm) c = Some tc
              /\ targs_ok (tab (module_trees wasm)) al K Sm c nf aw = true
              /\ own_ref al gl (reads_upto (module_trees wasm) k) ics ta tc wantf aw = true).
  { intros c Hi. unfold fids in Hi. apply in_map_iff in Hi. destruct Hi as ([c0 aw] & Ee & He).
    cbn [fst] in Ee. subst c0.
    destruct (callee_ok_sound _ _ _ _ _ _ _ _ _ c aw (Hfsd _ He)) as (nf & wantf & tc & H1 & H2 & H3 & H4).
    exists aw, nf, wantf, tc. split; [exact He |]. split; [exact H1 |]. split; [exact H2 |].
    split; [exact H3 | exact H4]. }
  (* the fifth rule's analysis of this function: with the list of the stores, and with the list of the calls *)
  assert (Hs : tsums_ok (tab (module_trees wasm)) al K Sm = true).
  { destruct Hm as (_ & _ & Hok). unfold all_ok in Hok. cbv zeta in Hok. apply andb_prop in Hok. exact (proj1 Hok). }
  assert (HR : exists R, seqa (an1 al (sm_of Sm) K (note_chk want)) tg (init n) = Some R).
  { destruct Hm as (_ & _ & Hok). unfold all_ok in Hok. cbv zeta in Hok. apply andb_prop in Hok.
    destruct Hok as [_ Hp]. rewrite forallb_forall in Hp. specialize (Hp (g, n, want) Hin). cbn [fst snd] in Hp.
    apply andb_prop in Hp. destruct Hp as [_ Hp]. unfold tprov_ok in Hp. rewrite Tg in Hp.
    apply andb_prop in Hp. destruct Hp as [_ Hp].
    destruct (seqa (an1 al (sm_of Sm) K (note_chk want)) tg (init n)) as [R|]; [| discriminate Hp].
    exists R. reflexivity. }
  destruct HR as (R & ER).
  destruct (args_trees_upto uo bo (tab (module_trees wasm)) tbl al K Sm g n argw Hs Hargs) as (tree & Ht2 & Hwa).
  rewrite Tg in Ht2. injection Ht2 as Etree. subst tree.
  pose proof (module_trees_nodup wasm g tg Tg) as NDg.
  destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
  (* every call of the tree: of the allocator; of a function that only reads; of a reference routine, one operand and
     no result, at a byte where the list gives the operand a parameter or a constant; or of a called function of the
     entry-condition shape, at a byte where the list gives each operand its condition names such sources *)
  assert (Hkind : forall q x np nr, In (q, x, np, nr) (calls tg) ->
            (x = al /\ np = 1%nat /\ nr = 1%nat)
            \/ (x <> al /\ 0 <= x
                /\ ((~ In x fids /\ In x (reads_upto (module_trees wasm) k))
                    \/ (~ In x fids /\ In x ics /\ np = 1%nat /\ nr = 0%nat /\ opnd_at argw q 0 = true)
                    \/ (exists aw, In (x, aw) fsd
                          /\ forall i, In i (names_of aw) ->
                               (i < np)%nat /\ opnd_at argw q (np - 1 - i) = true)))).
  { intros q x np nr Hq. pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
    destruct (Z.eq_dec x al) as [Ex | Ex].
    - subst x. rewrite Z.eqb_refl in Hk. apply andb_prop in Hk. destruct Hk as [Enp Enr].
      apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr. left. split; [reflexivity |]. split; [exact Enp | exact Enr].
    - pose proof Ex as Ex'. apply Z.eqb_neq in Ex'. rewrite Ex' in Hk.
      apply andb_prop in Hk. destruct Hk as [H0 Hk]. apply Z.leb_le in H0.
      right. split; [exact Ex |]. split; [exact H0 |].
      destruct (List.find (fun e : Z * list nat => fst e =? x) fs) as [e|] eqn:Ef.
      + right. right. apply find_some in Ef. destruct Ef as [Hine Ee]. apply Z.eqb_eq in Ee.
        unfold fs in Hine. apply in_map_iff in Hine. destruct Hine as ([c0 aw] & E0 & He0). cbn [fst snd] in E0.
        subst e. cbn [fst snd] in Ee, Hk. subst c0.
        exists aw. split; [exact He0 |].
        rewrite forallb_forall in Hk. intros i Hi. specialize (Hk i Hi). apply andb_prop in Hk. destruct Hk as [H1 H2].
        apply Nat.ltb_lt in H1. split; [exact H1 | exact H2].
      + assert (Hnf : ~ In x fids).
        { intros Hi. unfold fids in Hi. apply in_map_iff in Hi. destruct Hi as (e0 & Ee0 & He0).
          assert (Hin_fs : In (fst e0, names_of (snd e0)) fs)
            by (unfold fs; apply in_map_iff; exists e0; split; [reflexivity | exact He0]).
          pose proof (find_none _ _ Ef _ Hin_fs) as Hn. cbn [fst] in Hn. rewrite Ee0, Z.eqb_refl in Hn.
          discriminate Hn. }
        apply orb_prop in Hk. destruct Hk as [Hro | Hrf].
        * left. split; [exact Hnf |]. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez).
          apply Z.eqb_eq in Ez. subst z. exact Hz.
        * right. left. apply andb_prop in Hrf. destruct Hrf as [Hrf Hra].
          apply andb_prop in Hrf. destruct Hrf as [Hrf Enr]. apply andb_prop in Hrf. destruct Hrf as [Hi Enp].
          apply existsb_exists in Hi. destruct Hi as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
          apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr.
          split; [exact Hnf |]. split; [exact Hz |]. split; [exact Enp |]. split; [exact Enr | exact Hra]. }
  (* the table of answers under which the reference run is this execution *)
  remember (S d) as d1 eqn:Ed1.
  cbn [mfun] in Em. rewrite Tg in Em. injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  destruct (sim uo bo (Env path) Hd fuel tg s tr o sf NDg Em Hsf (Env path)) as (Or & _ & Lr & C).
  pose proof (Lr Or (fun j _ => agree_refl Or j)) as Rr.
  (* every call of the tree is answered by the callee's own execution *)
  assert (Hcall : forall q x np nr y, In (q, x, np, nr) (calls tg) -> In (q, y) tr ->
            0 <= x /\ (np <= length (cstk y))%nat
            /\ exists tx tr' o' sf',
                 tab (module_trees wasm) x = Some tx
                 /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d1 fuel (cev y :: path) x
                         (GuardPartModExec.frame np y) = Some (tr', o')
                 /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
                 /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                 /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)).
  { intros q x np nr y Hq Hy.
    assert (Hx : 0 <= x /\ exists tx, tab (module_trees wasm) x = Some tx).
    { destruct (Hkind q x np nr Hq) as [(Ex & _ & _) | (_ & H0 & [(_ & Hro) | [(_ & Hi & _) | (aw & Hf & _)]])].
      - subst x. split; [exact H0al |]. exists ta. exact Ta.
      - split; [exact H0 |]. exact (reads_tree (module_trees wasm) k x Hro).
      - split; [exact H0 |]. pose proof (Hics x Hi) as Hsx. unfold inc_shape in Hsx.
        destruct (tab (module_trees wasm) x) as [tx|]; [| discriminate Hsx]. exists tx. reflexivity.
      - split; [exact H0 |].
        destruct (callee_ok_sound _ _ _ _ _ _ _ _ _ x aw (Hfsd _ Hf)) as (nf & wantf & tc & _ & Tc & _).
        exists tc. exact Tc. }
    destruct Hx as (H0x & tx & Tx).
    destruct (C q x np nr y Hy Hq) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
    split; [exact H0x |]. split; [exact Hnp |].
    unfold Hd in Ha. cbv beta iota in Ha.
    assert (E0 : (0 <=? x) = true) by (apply Z.leb_le; exact H0x).
    rewrite E0, Tx in Ha. unfold hand in Ha.
    destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d1 fuel (cev y :: path) x
                (GuardPartModExec.frame np y)) as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (nr <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
    exists tx, tr', o', sf'. split; [exact Tx |]. split; [reflexivity |]. split; [exact Ee |].
    split; [apply Nat.leb_le; exact E1 |].
    unfold take_ans in B1, B2, B3. cbn [fst snd] in B1, B2, B3.
    split; [exact B1 |]. split; [exact B2 | exact B3]. }
  clear Lr C Em Hd. subst d1.
  (* so the run is one the fifth rule's statement speaks of, up to each of its states *)
  assert (Hupto : forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
            exec_r_upto uo bo (tab (module_trees wasm)) tbl (S d) g Or fuel s t1 p x).
  { intros t1 p x t2 Etr. unfold exec_r_upto. exists tg, tr, o, t2.
    split; [exact Tg |]. split; [exact Rr |]. split; [exact Etr |].
    intros q c np nr y Hq Hy _.
    assert (Hy' : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
    destruct (Hcall q c np nr y Hq Hy') as (H0c & Hnp & tx & tr' & o' & sf' & Tx & Ef & Ee & Hlen & B1 & B2 & B3).
    split; [exact Hnp |]. left. split; [exact H0c |].
    destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) (S d) fuel
                (cev y :: path) c (GuardPartModExec.frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
    exists O', fuel, (GuardPartModExec.frame np y), tr', o', sf'.
    split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
    - unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
      intros i Hi. unfold floc.
      replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
        by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
      rewrite Nat2Z.id. reflexivity.
    - unfold handed_back. split; [exact B1 |]. split; [exact B2 |].
      intros Enr. subst nr. rewrite B3. destruct (cstk sf') as [|v0 rest0]; [cbn [length] in Hlen; lia |].
      exists rest0. reflexivity. }
  (* the address of each store: what `mine` holds of *)
  assert (Hnone : forall q c np, In (q, c, np, 1%nat) (calls tg) -> c <> al -> ~ In c fids ->
            forall d' O' fuel' s' tr' o' n0 v,
              ~ alloc_in_sz uo bo (tab (module_trees wasm)) tbl al d' c O' fuel' s' tr' o' n0 v).
  { intros q c np Hq Hne Hnf d' O' fuel' s' tr' o' n0 v Hai.
    destruct (Hkind q c np 1%nat Hq)
      as [(Ex & _) | (_ & _ & [(_ & Hro) | [(_ & _ & _ & Enr & _) | (aw & Hf & _)]])].
    - exact (Hne Ex).
    - exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d' c O' fuel' s' tr' o' n0 v Hro Hai).
    - discriminate Enr.
    - apply Hnf. unfold fids. apply in_map_iff. exists (c, aw). split; [reflexivity | exact Hf]. }
  assert (Hfs' : forall q c np, In (q, c, np, 1%nat) (calls tg) -> In c fids ->
            exists tc, tab (module_trees wasm) c = Some tc
              /\ forall d' O' fuel' s' tr' o' n0 v,
                   alloc_in_sz uo bo (tab (module_trees wasm)) tbl al (S d') c O' fuel' s' tr' o' n0 v ->
                   exists q1 y1 rest1,
                     In (q1, al, 1%nat, 1%nat) (calls tc) /\ In (q1, y1) tr' /\ v = oval O' (cev y1) 0%nat
                     /\ cstk y1 = n0 :: rest1).
  { intros q c np _ Hi. destruct (Hcallee c Hi) as (aw & nf & wantf & tc & _ & _ & Tc & _ & Hownf).
    exists tc. split; [exact Tc |]. intros d' O' fuel' s' tr' o' n0 v Hai.
    exact (own_ref_allocs wasm al gl k ics ta tc wantf aw Ta Hownf uo bo tbl d' c O' fuel' s' tr' o' n0 v Tc Hai). }
  assert (Hcall' : forall q x np nr y, In (q, x, np, nr) (calls tg) -> In (q, y) tr -> x <> al ->
            exists tx tr' o' sf',
              tab (module_trees wasm) x = Some tx
              /\ mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel (cev y :: path) x
                      (GuardPartModExec.frame np y) = Some (tr', o')
              /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
              /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)).
  { intros q x np nr y Hq Hy _.
    destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tx & tr' & o' & sf' & Tx & Ef & Ee & Hlen & _ & _ & B3).
    exists tx, tr', o', sf'. split; [exact Tx |]. split; [exact Ef |]. split; [exact Ee |].
    split; [exact Hlen | exact B3]. }
  set (MINE := mine wasm al tg uo bo tbl Env Tgt Or d fuel path fids).
  assert (Hprov : forall p l t1 x t2 a0, In (Z.of_nat p, 1%nat, l) want -> tr = t1 ++ (p, x) :: t2 ->
            nth_error (cstk x) 1 = Some a0 ->
            from (cloc s) (fun _ => True) (MINE t1) l a0).
  { intros p l t1 x t2 a0 Hl Etr Hv.
    destruct (mine_upto wasm al ta tg Ta Hsh uo bo tbl Env Tgt Or d fuel path fids K Sm s tr o Hs Rr Hnone Hfs' Hcall'
                (note_chk want) (note_chk_stk want) n R ER t1 p x t2 Etr) as (nd & a & Hp' & Hnn & Hsim).
    apply (noted_chk _ _ _ want [(p, x)]) with (p := p) (k := 1%nat) (x := x);
      [| exact Hl | left; reflexivity | exact Hv].
    intros p' x' [Hx | []]. injection Hx as <- <-.
    exists nd, a. split; [exact Hp' | split; [exact Hnn | exact Hsim]]. }
  (* along the events *)
  set (J := ownedc wasm al gl tg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids).
  assert (J0 : J [] (mg_of s)).
  { exists os1. unfold mg_of. cbn [fst snd]. split; [exact Hc |]. split.
    - intros n0 v [H | H].
      + destruct H as (q & np & y & rest & _ & [] & _).
      + destruct H as (q & c & np & nr & y & tr' & o' & tc & q1 & y1 & rest1 & tr'' & o'' & sf'' & rest''
                       & _ & _ & [] & _).
    - intros o0 Ho0 Hv0. exists o0. split; [exact Ho0 |]. split; [exact Hv0 |]. split; reflexivity. }
  assert (Hst : steps_ok uo bo Or J [] (ncalls tg) (plains tg) (calls tg) tr).
  { split; [| split].
    - (* an instruction that is no call and writes nothing *)
      intros t1 q y t2 Et Hq Hj. cbn [app] in Hj |- *.
      exact (ownedc_stay wasm al gl tg NDg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids t1 q y _
               Hq Hj).
    - (* a writing instruction *)
      intros t1 q i y t2 s' Et Hqi Hwq Hp Hj. cbn [app] in Hj |- *.
      pose proof (Hplains _ Hqi) as Hpi. cbn [snd] in Hpi.
      assert (Hi : (exists g0, i = QGSet g0) \/ own_store want (q, i) = true).
      { destruct i; try (right; exact Hpi). left. eexists. reflexivity. }
      destruct Hi as [(g0 & Ei) | Hos].
      + (* a `global.set` of a global other than the frontier's *)
        subst i. cbv beta iota in Hpi. apply negb_true_iff in Hpi. apply Z.eqb_neq in Hpi.
        exact (ownedc_gset wasm al gl tg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids
                 (t1 ++ [(q, y)]) g q g0 y s' Tg Hqi Hpi Hp
                 (ownedc_stay wasm al gl tg NDg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids t1 q y _
                    (plains_ncalls tg q _ Hqi) Hj)).
      + (* a store into what `mine` holds of *)
        destruct (own_store_writes want q i Hos Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
        subst i.
        assert (Ey : exists v a rest, cstk y = v :: a :: rest).
        { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
          destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
        destruct Ey as (v & a & rest & Ey).
        assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
        destruct (Hprov q l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
        destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
        exact (ownedc_store wasm al gl ta tg Ta Hgl NDg uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) d fuel
                 path fids t1 q y s' op ofs w v a rest n0 Hj (plains_ncalls tg q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hsrc).
    - (* a call *)
      intros t1 q x np nr y t2 Et Hq Hnp Hj. cbn [app] in Hj |- *.
      assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
      destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tx & tr' & o' & sf' & Tx & Ef & Ee & Hlen & B1 & B2 & B3).
      (* no other call stands at this byte *)
      assert (Hone : forall c' np' nr', In (q, c', np', nr') (calls tg) -> c' = x /\ np' = np /\ nr' = nr).
      { intros c' np' nr' Hq'. destruct (calls_once_one tg q x np nr c' np' nr' Honce Hq Hq') as (E1 & E2 & E3).
        split; [symmetry; exact E1 |]. split; symmetry; assumption. }
      destruct (Hkind q x np nr Hq)
        as [(Ex & Enp & Enr)
           | (Hne & H0x & [(Hnf & Hro) | [(Hnf & Hi & Enp & Enr & Hra) | (aw & Hf & Hops)]])].
      + (* of the allocator *)
        subst x np nr.
        destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
        destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
        rewrite B1, B2.
        apply (ownedc_alloc wasm al gl ta tg Ta Hgl Hsh Honce uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s)
                 d fuel path fids Hfsal' t1 q y n00 rest00 sf' r rest' Hj Ey Hq).
        * exists (S d), fuel, tr', o'. split; [| exact Ee].
          unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef.
        * exact Esf.
        * exact (Hroom q 1%nat y n00 rest00 Hq Hy Ey).
        * rewrite B3. reflexivity.
      + (* of a function that only reads: memory and the globals as they were *)
        pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k x (reads_in_tro (module_trees wasm) k x Hro)
                      (S d) fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee) as Ek.
        unfold mg_of, GuardPartModExec.frame in Ek. cbn [cmem cglo] in Ek. injection Ek as Em' Eg'.
        rewrite B1, B2, Em', Eg'.
        apply (ownedc_more wasm al gl tg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids t1 q y _);
          [| | exact Hj].
        * intros np' Hq'. destruct (Hone al np' 1%nat Hq') as (E & _). exact (Hne (eq_sym E)).
        * intros c' np' nr' Hq' Hin'. destruct (Hone c' np' nr' Hq') as (E & _). subst c'. exact (Hnf Hin').
      + (* of the routine that takes a reference *)
        subst np nr.
        destruct (cstk y) as [|v rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
        destruct (opnd_at_in argw q 0%nat Hra) as (l & Hl & Hpa).
        assert (Hv : nth_error (cstk y) 0 = Some v) by (rewrite Ey; reflexivity).
        destruct (Hwa q 0%nat l Hl (S d) Or fuel s t1 y (Hupto t1 q y t2 Et) v Hv) as (r & Hr & Hsrc).
        assert (Hok : okv wasm ics glo os1 v).
        { destruct (pc_all_in l Hpa r Hr) as [(i & Er) | (c0 & Er)]; subst r; cbn [is_src] in Hsrc; rewrite Hsrc.
          - exact (Hentry (Z.of_nat q) 0%nat l i Hl Hr).
          - exact (Hconst (Z.of_nat q) 0%nat l c0 Hl Hr). }
        assert (Hends : ends uo bo wasm tbl Env Tgt x (floc 1 [v]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat).
        { exists (S d), fuel, tr', o'. split; [| exact Ee].
          unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef. }
        assert (Hno : forall np', ~ In (q, al, np', 1%nat) (calls tg)).
        { intros np' Hq'. destruct (Hone al np' 1%nat Hq') as (E & _). exact (Hne (eq_sym E)). }
        assert (Hnfs : forall c' np' nr', In (q, c', np', nr') (calls tg) -> ~ In c' fids).
        { intros c' np' nr' Hq' Hin'. destruct (Hone c' np' nr' Hq') as (E & _). subst c'. exact (Hnf Hin'). }
        rewrite B1, B2.
        destruct Hok as [(o0 & Ho0 & Hv0 & Ep) | Hst0].
        * (* the pointer of a live object of the entry list *)
          apply (ownedc_inc wasm al gl ta tg Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) d fuel path
                   fids t1 q y v rest00 sf' x o0 Hj Ey Hno Hnfs (Hics x Hi) Hends Ho0 Hv0 Ep).
          apply (Hcount q x y v rest00 Hq Hi Hy Ey).
          intros gi Hfl. unfold GuardPartResv.rv_below. apply Z.ltb_ge.
          pose proof (live_above wasm al gl ta Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W (cmem s) (cglo s) os1 o0
                        Hc Ho0 Hv0) as Hb.
          pose proof (Hfloor x gi Hi Hfl) as Hfl2. rewrite <- Ep. lia.
        * (* a pointer under the routine's floor *)
          destruct (Hst0 x Hi) as (gi & Hfl & Hns & Hbel).
          exact (ownedc_incs wasm al gl tg uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids t1 q y v
                   rest00 sf' x gi Hj Ey Hno Hnfs (Hics x Hi) Hfl Hns Hbel Hends).
      + (* of a function of the entry-condition shape: ITS ENTRY CONDITION IS DERIVED, AND ITS THEOREM APPLIED *)
        assert (Hxin : In x fids) by (unfold fids; apply in_map_iff; exists (x, aw); split; [reflexivity | exact Hf]).
        destruct (callee_ok_sound _ _ _ _ _ _ _ _ _ x aw (Hfsd _ Hf)) as (nf & wantf & tc & Hinask & Tc & Hargsf & Hownf).
        rewrite Tx in Tc. injection Tc as <-.
        rewrite B1, B2.
        apply (ownedc_call wasm al gl tg Honce uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) d fuel path fids Hfsal'
                 t1 q y x np nr tr' o' sf' tx Hj Hq Hxin Ef Tx).
        intros osc Hcc Hkc.
        assert (Hroom_c : forall q1 np1 y1 n0 rest, In (q1, al, np1, 1%nat) (calls tx) -> In (q1, y1) tr' ->
                  cstk y1 = n0 :: rest -> al_ok uo Env gl (cev y :: path) (cev y1) (cmem y1) (cglo y1) n0).
        { intros q1 np1 y1 n0 rest H1 H2 H3.
          exact (Hroomc q x np nr y tr' o' tx q1 np1 y1 n0 rest Hq Hxin Hy Ef Tx H1 H2 H3). }
        assert (Hentry_c : forall q1 l1 i, In (q1, 0%nat, l1) aw -> In (SParam i) l1 ->
                  (exists o0, In o0 osc /\ olive o0 = true
                              /\ optr o0 = cloc (GuardPartModExec.frame np y) (Z.of_nat i))
                  \/ (forall x', In x' ics ->
                        exists gi, GuardPartStrictGrow.floor_of wasm x' gi
                                   /\ never_sets (module_trees wasm) gi = true
                                   /\ GuardPartResv.rv_below glo gi (cloc (GuardPartModExec.frame np y) (Z.of_nat i))
                                      = true)).
        { intros q1 l1 i Hl1 Hi1.
          destruct (Hops i (names_of_in aw q1 l1 i Hl1 Hi1)) as (Hlt & Harg).
          destruct (opnd_at_in argw q (np - 1 - i)%nat Harg) as (l & Hl & Hpa).
          assert (Eloc : cloc (GuardPartModExec.frame np y) (Z.of_nat i) = nth (np - 1 - i) (cstk y) 0).
          { unfold GuardPartModExec.frame. cbn [cloc]. unfold floc.
            replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
              by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
            rewrite Nat2Z.id. reflexivity. }
          assert (Hv : nth_error (cstk y) (np - 1 - i) = Some (nth (np - 1 - i) (cstk y) 0)).
          { apply nth_error_nth'. lia. }
          destruct (Hwa q (np - 1 - i)%nat l Hl (S d) Or fuel s t1 y (Hupto t1 q y t2 Et) _ Hv) as (r & Hr & Hsrc).
          rewrite Eloc.
          assert (Hok : okv wasm ics glo os1 (nth (np - 1 - i) (cstk y) 0)).
          { destruct (pc_all_in l Hpa r Hr) as [(j & Er) | (c0 & Er)]; subst r; cbn [is_src] in Hsrc; rewrite Hsrc.
            - exact (Hentry (Z.of_nat q) (np - 1 - i)%nat l j Hl Hr).
            - exact (Hconst (Z.of_nat q) (np - 1 - i)%nat l c0 Hl Hr). }
          destruct Hok as [(o0 & Ho0 & Hv0 & Ep) | Hst0].
          - left. destruct (Hkc o0 Ho0 Hv0) as (o1 & Ho1 & Hv1 & Hp1).
            exists o1. split; [exact Ho1 |]. split; [exact Hv1 |]. rewrite Hp1. exact Ep.
          - right. exact Hst0. }
        assert (Hcount_c : forall q1 x1 y1 v rest, In (q1, x1, 1%nat, 0%nat) (calls tx) -> In x1 ics ->
                  In (q1, y1) tr' -> cstk y1 = v :: rest ->
                  (exists o0, In o0 osc /\ olive o0 = true /\ optr o0 = v) ->
                  word (cmem y1) (u32 v) < 4294967295).
        { intros q1 x1 y1 v rest H1 H2 H3 H4 (o0 & Ho0 & Hv0 & Ep).
          apply (Hcountc q x np nr y tr' o' tx q1 x1 y1 v rest Hq Hxin Hy Ef Tx H1 H2 H3 H4).
          intros gi Hfl. unfold GuardPartResv.rv_below. apply Z.ltb_ge.
          pose proof (live_above wasm al gl ta Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W (cmem y) (cglo y) osc o0
                        Hcc Ho0 Hv0) as Hb.
          pose proof (Hfloor x1 gi H2 Hfl) as Hfl2. rewrite <- Ep. lia. }
        destruct (own_ref_chain_more wasm al K hp Sm asks Hm x nf wantf Hinask ta gl tx k ics aw Ta Hgl Hsh Tx HicsB
                    Hargsf Hownf uo bo tbl Env Tgt Hclz B mem glo os L F W d fuel (cev y :: path)
                    (GuardPartModExec.frame np y) tr' o' sf' osc Hcc Ef (end_outst _ _ Ee) Hroom_c Hentry_c Hcount_c)
          as (os2 & Hc2 & Hkeep2 & Hfin).
        exists os2. split; [exact Hc2 |]. split; [exact Hkeep2 | exact Hfin]. }
  destruct (walk uo bo Or J fuel tg s tr o [] Rr Hgrow J0 Hst sf Hsf) as (os2 & Hc2 & _ & Hkeep).
  exists os2. split; [exact Hc2 | exact Hkeep].
Qed.

Print Assumptions mfun_exec_ans.
Print Assumptions own_ref_allocs.
Print Assumptions ownedc_call.
Print Assumptions mine_upto.
Print Assumptions own_call_chain.
