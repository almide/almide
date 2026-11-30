(* Almide trust spine — through the calls, the allocator's and the free
   routine's calls accounted for by runs of their own trees.

   GuardSet.v, GuardComposeArgs.v and GuardParts.v take what a call of the
   allocator changes as a premise; GuardParts.v takes the free routine's so
   too, and GuardFreeSet.v replaces that one by a run of the routine's tree.
   Here both are runs:

     `exec_p`        an execution through the calls in which a call
                       of the allocator is a run of the allocator's tree that
                       makes no call, grows no memory and enters no loop
                       (GuardAllocRun.v's `wild`), entered with the memory the
                       call was come to, ended in a state whose memory the
                       caller goes on with and whose top of stack is the
                       value the caller is handed; the call has its operand;
                       of the free routine is a run of its tree off the large
                       free list's path (GuardFreeSet.v's clause);
                       of a function in `prem` (the host's) leaves the bytes
                       asked about as it found them -- a premise;
                       of any other function is an execution of it;
     `exec_p_keeps`  in such an execution the bytes asked about are, in every
                     state of the outermost run and at its end, what they
                     were. No premise is left about what the allocator's
                     code or the free routine's code changes;
     `set_keeps_p`   the closed statement about a set of a module's
                     functions: of the allocator's tree, as the kernel reads
                     it off the module's bytes, GuardAllocRun.v's
                     `alloc_writes` is shown; the free routine's tree is
                     `free_tree`; the heap starts at 100 or above; the
                     functions still premised are imports.

   What it does NOT say. An execution with a call of the allocator that
   exits for want of memory, grows memory or takes the large free list is
   no `exec_p`, and neither is one with a free of a block above the size
   classes: of those nothing is said here (GuardParts.v's statement, with
   its premises, still is). What is asked of the bytes: at or above the
   heap's start, in no block an activation was handed by the allocator
   (`in_fresh`: the reader's, as before), not among the twelve at an address
   a named local held, not a freed block's first payload word. That those
   hold of the bytes of a live block is the allocator's invariant
   (StructuralAlloc.v, FreeList.v: their own semantics), not tied to this
   one. `exec_p` is this file's own account of a call; an execution in
   which a call does not return is not one; a host function's effect stays
   a premise. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose GuardCalls GuardSet GuardComposeArgs GuardParts
  GuardFreeRun GuardFreeSet GuardAllocRun.
Import ListNotations.
Open Scope Z_scope.

(* ══ A CALL OF THE ALLOCATOR IS AT ONE OF ITS BYTES ════════════════════ *)

Section NodeAll.

Variable Pn : node -> Prop.
Hypothesis Hplain : forall p i, Pn (NPlain p i).
Hypothesis Hblock : forall p res body, Forall Pn body -> Pn (NBlock p res body).
Hypothesis Hloop : forall p res body, Forall Pn body -> Pn (NLoop p res body).
Hypothesis Hif : forall p res he thn els, Forall Pn thn -> Forall Pn els -> Pn (NIf p res he thn els).
Hypothesis Hbr : forall p l, Pn (NBr p l).
Hypothesis Hbrif : forall p l, Pn (NBrIf p l).
Hypothesis Hbrt : forall p ls d, Pn (NBrTable p ls d).
Hypothesis Hret : forall p, Pn (NReturn p).
Hypothesis Hunr : forall p, Pn (NUnreachable p).
Hypothesis Hcall : forall p x np nr, Pn (NCall p x np nr).
Hypothesis Hother : forall p np nr wm, Pn (NOther p np nr wm).

Fixpoint node_all (n : node) : Pn n :=
  let all := fix go (b : list node) : Forall Pn b :=
               match b with
               | [] => Forall_nil Pn
               | x :: r => Forall_cons x (node_all x) (go r)
               end in
  match n with
  | NPlain p i => Hplain p i
  | NBlock p res body => Hblock p res body (all body)
  | NLoop p res body => Hloop p res body (all body)
  | NIf p res he thn els => Hif p res he thn els (all thn) (all els)
  | NBr p l => Hbr p l
  | NBrIf p l => Hbrif p l
  | NBrTable p ls d => Hbrt p ls d
  | NReturn p => Hret p
  | NUnreachable p => Hunr p
  | NCall p x np nr => Hcall p x np nr
  | NOther p np nr wm => Hother p np nr wm
  end.

End NodeAll.

Lemma events_aposs_list : forall alloc b,
  Forall (fun n => forall q, In (q, Some alloc) (events1 n) -> In q (aposs1 alloc n)) b ->
  forall q, In (q, Some alloc) (flat_map events1 b) -> In q (flat_map (aposs1 alloc) b).
Proof.
  intros alloc b H. induction H as [|n r Hn _ IH]; intros q Hq; cbn [flat_map] in *; [contradiction |].
  apply in_app_or in Hq. apply in_or_app. destruct Hq as [Hq | Hq]; [left; exact (Hn q Hq) | right; exact (IH q Hq)].
Qed.

Lemma events1_aposs : forall alloc n q, In (q, Some alloc) (events1 n) -> In q (aposs1 alloc n).
Proof.
  intros alloc.
  apply (node_all (fun n => forall q, In (q, Some alloc) (events1 n) -> In q (aposs1 alloc n))).
  - intros p i q H. cbn [events1 In] in H. contradiction.
  - intros p res body Hb q H. cbn [events1 aposs1] in *. exact (events_aposs_list alloc body Hb q H).
  - intros p res body Hb q H. cbn [events1 aposs1] in *. exact (events_aposs_list alloc body Hb q H).
  - intros p res he thn els Ht He q H. cbn [events1 aposs1] in *.
    apply in_app_or in H. apply in_or_app.
    destruct H as [H | H];
      [left; exact (events_aposs_list alloc thn Ht q H) | right; exact (events_aposs_list alloc els He q H)].
  - intros p l q H. cbn [events1 In] in H. contradiction.
  - intros p l q H. cbn [events1 In] in H. contradiction.
  - intros p ls d q H. cbn [events1 In] in H. contradiction.
  - intros p q H. cbn [events1 In] in H. contradiction.
  - intros p q H. cbn [events1 In] in H. contradiction.
  - intros p x np nr q H. cbn [events1 aposs1 In] in *. destruct H as [H | []].
    injection H as <- <-. rewrite Z.eqb_refl. left. reflexivity.
  - intros p np nr wm q H. cbn [events1] in H.
    destruct wm; [destruct H as [H | []]; discriminate H | contradiction].
Qed.

Lemma events_aposs : forall alloc ns q, In (q, Some alloc) (events ns) -> In q (aposs alloc ns).
Proof.
  intros alloc ns q H. unfold events in H. unfold aposs.
  apply (events_aposs_list alloc ns); [| exact H].
  apply Forall_forall. intros n _ q' Hq'. exact (events1_aposs alloc n q' Hq').
Qed.

(* ══ THE EXECUTION ═════════════════════════════════════════════════════ *)

Section ExecParts.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable alloc : Z.

(* The functions whose calls are premises (the host's). *)
Variable prem : list Z.

(* The free routine, and the allocator's tree. *)
Variable fr : Z.
Variable atree : list node.

Variable H0 : Z.
Variable parts : Z -> option (list node * list wcert).
Variable P : Z -> Prop.

Fixpoint exec_p (d : nat) (g : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) : Prop :=
  match d with
  | 0%nat => False
  | S d' =>
      exists tree J,
        parts g = Some (tree, J)
        /\ run uo bo Or fuel tree s = (tr, o)
        /\ in_space Or alloc tree tr
        /\ (forall x, P x -> ~ in_fresh Or alloc tree tr x)
        /\ (forall c b, In c J -> snd c = Some b -> forall z, P z -> ~ held b s z)
        /\ (forall q e y, In (q, e) (events tree) -> In (q, y) tr ->
              match e with
              | None => False
              | Some x =>
                  (In x prem /\ forall z, P z -> omem Or (cev y) z = cmem y z)
                  \/ (x = alloc
                      /\ exists O' fuel' s' tr' o' sf sz,
                           run uo bo O' fuel' atree s' = (tr', o')
                           /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
                           /\ (forall q' y', In (q', y') tr' -> ~ In q' (wild atree))
                           /\ hd_error (cstk y) = Some sz
                           /\ hd_error (cstk sf) = Some (oval Or (cev y) 0%nat))
                  \/ (x = fr
                      /\ exists O' fuel' s' tr' o' sf,
                           run uo bo O' fuel' free_tree s' = (tr', o')
                           /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
                           /\ (forall y', ~ In (free_large, y') tr')
                           /\ (forall z, P z ->
                                 ~ (u32 (cloc s' 0) + 12 <= z < u32 (cloc s' 0) + 16)))
                  \/ exists O' fuel' s' tr' o' sf,
                       exec_p d' x O' fuel' s' tr' o'
                       /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
              end)
  end.

Hypothesis Hjudged : forall g tree J, parts g = Some (tree, J) ->
  covered tree (map fst J) = true /\ Forall (judged_h alloc H0 tree) J /\ args_only tree J = true.

Hypothesis Hlow : forall x, P x -> H0 <= x.

(* The thirteen list heads end below the heap. *)
Hypothesis Hheap : 100 <= H0.

Hypothesis Halloc : alloc_writes atree.

Theorem exec_p_keeps : forall d g Or fuel s tr o,
  exec_p d g Or fuel s tr o ->
  (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
  /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).
Proof.
  induction d as [|d IH]; intros g Or fuel s tr o He; cbn [exec_p] in He; [contradiction |].
  destruct He as (tree & J & Ht & Hr & Hsp & Hfr & Hheld & Hc).
  destruct (Hjudged g tree J Ht) as (Hcov & HJ & Ha).
  apply (writes_kept_args_calls alloc H0 tree J Hcov HJ Ha uo bo Or fuel s tr o P Hr);
    [| exact Hsp | exact Hfr | exact Hlow | exact Hheld].
  intros q e y Hev Hy x Hx. specialize (Hc q e y Hev Hy).
  destruct e as [c|]; [| contradiction].
  destruct Hc as [[_ Hal]
                 | [(Ec & O' & fuel' & s' & tr' & o' & sf & sz & Hrun & Em & Hout & Eo & Htame & Hsz & Hret)
                   | [(_ & O' & fuel' & s' & tr' & o' & sf & Hrun & Em & Hout & Eo & Hsm & Hfirst)
                     | (O' & fuel' & s' & tr' & o' & sf & Hex & Em & Hout & Eo)]]].
  - exact (Hal x Hx).
  - subst c.
    destruct (Halloc uo bo O' fuel' s' tr' o' Hrun Htame sf Hout) as (r & rest & Es & Hk).
    rewrite Es in Hret. cbn [hd_error] in Hret. injection Hret as ->.
    rewrite Eo, (Hk x), Em; [reflexivity | |].
    + intro Hb. specialize (Hlow x Hx). lia.
    + intro Hb. apply (Hfr x Hx). exists q, y, sz.
      split; [exact Hy |]. split; [exact (events_aposs alloc tree q Hev) |]. split; [exact Hsz |].
      pose proof (Z.mod_pos_bound sz M32 ltac:(unfold M32; lia)) as Hp.
      unfold PAYLOAD. unfold u32 in *. lia.
  - destruct (free_keeps uo bo O' fuel' s' tr' o' P H0 Hrun Hsm Hheap Hlow Hfirst) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
  - destruct (IH c O' fuel' s' tr' o' Hex) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
Qed.

End ExecParts.

Print Assumptions exec_p_keeps.

(* ══ A SET OF A MODULE'S FUNCTIONS ═════════════════════════════════════ *)

(* Of the tree the kernel reads for function `a` off the module's bytes,
   GuardAllocRun.v's `alloc_writes` is shown (by that file's one script, on
   this module's tree). *)
Definition alloc_shown (wasm : list Z) (a : Z) (atree : list node) : Prop :=
  module_tree wasm a = Some atree /\ alloc_writes atree.

Definition set_keeps_p (wasm : list Z) (alloc fr : Z) (T : list Z) (S : list (Z * list wcert)) : Prop :=
  one_memory wasm = true
  /\ free_shipped wasm fr
  /\ Forall (fun x => is_import wasm x = true) T
  /\ exists atree, alloc_shown wasm alloc atree
  /\ exists H0, module_heap wasm alloc H0
  /\ 100 <= H0
  /\ set_closed_a wasm alloc (fr :: T) S
  /\ forall uo bo (P : Z -> Prop),
       (forall x, P x -> H0 <= x) ->
       forall d g Or fuel s tr o,
         exec_p uo bo alloc T fr atree (set_parts wasm S) P d g Or fuel s tr o ->
         (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
         /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem set_keeps_p_intro : forall wasm alloc fr atree H0 T S,
  one_memory wasm = true ->
  free_shipped wasm fr ->
  Forall (fun x => is_import wasm x = true) T ->
  alloc_shown wasm alloc atree ->
  module_heap wasm alloc H0 ->
  100 <= H0 ->
  set_closed_a wasm alloc (fr :: T) S ->
  set_judged_a wasm alloc H0 S ->
  set_keeps_p wasm alloc fr T S.
Proof.
  intros wasm alloc fr atree H0 T S H1 Hf HT Hs Hh H100 Hc HJ.
  split; [exact H1 |]. split; [exact Hf |]. split; [exact HT |]. exists atree. split; [exact Hs |].
  exists H0. split; [exact Hh |]. split; [exact H100 |]. split; [exact Hc |].
  intros uo bo P Hlow d g Or fuel s tr o He.
  apply (exec_p_keeps uo bo alloc T fr atree H0 (set_parts wasm S) P) with (d := d) (g := g) (Or := Or) (fuel := fuel);
    [| exact Hlow | exact H100 | exact (proj2 Hs) | exact He].
  intros g' tree J Hp. unfold set_parts in Hp.
  destruct (certs_of S g') as [J'|] eqn:Ec; [| discriminate Hp].
  destruct (module_tree wasm g') as [tree'|] eqn:Et; [| discriminate Hp].
  injection Hp as <- <-.
  unfold set_judged_a in HJ. rewrite Forall_forall in HJ.
  destruct (HJ (g', J') (certs_of_in S g' J' Ec)) as (tree2 & Ht2 & Hcov & Hj & Ha). cbn [fst snd] in *.
  rewrite Et in Ht2. injection Ht2 as <-.
  split; [exact Hcov |]. split; [exact Hj | exact Ha].
Qed.

Print Assumptions set_keeps_p_intro.
