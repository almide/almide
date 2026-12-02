(* A COMPUTED EXECUTION WRITES INSIDE THE MEMORY THE MODULE STARTS WITH.

   GuardPartOwnRun.v has the kernel compute, of a function of the wider shape,
   the module's own execution from the state the module starts in, and says
   with no premise left that it ends in a state of the chain. GuardPartWithin.v
   says the stores of such a function lie below the frontier the execution
   ends with. Here the kernel also COMPARES THAT FRONTIER WITH THE BYTES OF
   THE PAGES THE MODULE STARTS WITH:

     own_run_e, own_run_in, own_runs_e   the computation of GuardPartOwnRun.v's
                       `own_run_n`, with one more answer: whether the frontier
                       the execution ends with is at most `pg * 65536`, `pg`
                       the pages the memory section starts with.
     own_run_within    when that is `true`: AT EVERY STORE OF THE FUNCTION'S OWN
                       TREE in that execution, the bytes written lie from
                       twelve past the heap's start to the end of those pages.
                       No premise is left: the kernel accepted the module's
                       statement of the fifth rule and computed `true`.
     own_runs_e_chain, own_runs_within   of every function of the list
                       `own_runs_e` computes: what `own_run_closed` says; and,
                       of those with `true`, what `own_run_within` says.

   NOT SAID:
   - anything of an engine. The execution is the model's; the pages are the
     number the module's memory section holds. That an engine's memory is
     that many pages when the function is entered, and that it runs the
     function as the model does, is outside (the comparison tests put the
     model against two engines; they are tests).
   - anything of a LOAD, or of the stores inside the allocator's own run (its
     writes are into the heads of the free lists, under the heap's start, and
     the head of the block it answers, under the frontier: what its run leaves
     changed, GuardPartHeapAlloc.v's `alloc_to` -- not where each store went).
   - anything of another execution of the function: this one is entered from
     the state the module starts in, every local 0, the environment
     GuardPartOwnRun.v's `told`.
   - that a function the computation says `false` of writes outside. *)
From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapAlloc GuardPartHeapSeq GuardPartSegs GuardPartHeapStart
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardWasmRefDiff GuardPartReal GuardPartOwnRun GuardPartWithin.
Import ListNotations.
Open Scope Z_scope.

Definition own_run_e (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (al : Z) (asks : list ask) (d fuel : nat) (f : Z) : option (nat * nat * bool) :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT f, List.find (fun a : ask => fst (fst a) =? f) asks with
      | Some tf, Some a =>
          if own_wide al gl ro ta tf (snd a)
          then match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel
                          [] f (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) with
               | Some (tr, o) =>
                   match end_state o with
                   | Some sf => if allocs_ok pg al gl tf tr
                                then Some (allocs_met al tf tr, stores_in tf, u32 (cglo sf gl) <=? pg * 65536)
                                else None
                   | None => None
                   end
               | None => None
               end
          else None
      | _, _ => None
      end
  end.

Definition own_run_in (wasm : list Z) (al hp : Z) (asks : list ask) (ng d fuel k : nat) (f : Z) : bool :=
  match own_run_pre wasm al hp ng k with
  | Some pre => match own_run_e pre al asks d fuel f with Some (_, _, b) => b | None => false end
  | None => false
  end.

(* The functions of `fs` the computation of GuardPartOwnRun.v says `true` of,
   each with its two numbers and whether the frontier it ends with is within
   the pages the module starts with. *)
Definition own_runs_e (wasm : list Z) (al hp : Z) (asks : list ask) (ng d fuel k : nat) (fs : list Z)
  : list (Z * (nat * nat * bool)) :=
  match own_run_pre wasm al hp ng k with
  | Some pre => flat_map (fun f => match own_run_e pre al asks d fuel f with
                                   | Some cwb => [(f, cwb)]
                                   | None => []
                                   end) fs
  | None => []
  end.

(* It is `own_run_n`'s computation. *)
Lemma own_run_e_n : forall pre al asks d fuel f c w b,
  own_run_e pre al asks d fuel f = Some (c, w, b) -> own_run_n pre al asks d fuel f = Some (c, w).
Proof.
  intros pre al asks d fuel f c w b H.
  destruct pre as [[[[[[MT ta] gl] segs] pg] glos] ro]. unfold own_run_e in H. unfold own_run_n.
  destruct (tab MT f) as [tf|]; [| discriminate H].
  destruct (List.find (fun a : ask => fst (fst a) =? f) asks) as [a|]; [| discriminate H].
  destruct (own_wide al gl ro ta tf (snd a)); [| discriminate H].
  destruct (mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
                 (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat)) as [[tr o]|]; [| discriminate H].
  destruct (end_state o) as [sf|]; [| discriminate H].
  destruct (allocs_ok pg al gl tf tr); [| discriminate H].
  injection H as <- <- _. reflexivity.
Qed.

Theorem own_run_within : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall ng d fuel k f,
  own_run_in wasm al hp asks ng d fuel k f = true ->
  exists gl segs pg tf tr o sf,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ tab (module_trees wasm) f = Some tf
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ u32 (cglo sf gl) <= pg * 65536
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         hp + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= pg * 65536.
Proof.
  intros wasm al K hp Sm asks Hm ng d fuel k f H.
  unfold own_run_in, own_run_pre in H.
  destruct (start_ok wasm al) eqn:Hs; [| discriminate H].
  destruct (tab (module_trees wasm) al) as [ta|] eqn:Ta; [| discriminate H].
  destruct (module_segs wasm) as [segs|] eqn:Sg; [| discriminate H].
  destruct (start_pages wasm) as [pg|] eqn:Pg; [| discriminate H].
  destruct (first_gget ta) as [gl|] eqn:Hgl; [| discriminate H].
  set (glos := glos_of wasm ng) in *.
  destruct (module_global wasm gl) as [H0|] eqn:Hg; [| discriminate H].
  destruct (rlook glos gl =? H0) eqn:Hg0; [| discriminate H]. apply Z.eqb_eq in Hg0.
  destruct (H0 =? hp) eqn:Ehp; [| discriminate H]. apply Z.eqb_eq in Ehp. cbn [andb] in H.
  rewrite Ehp in Hg, Hg0. clear Ehp H0.
  unfold own_run_e in H.
  destruct (tab (module_trees wasm) f) as [tf|] eqn:Tf; [| discriminate H].
  destruct (List.find (fun a : ask => fst (fst a) =? f) asks) as [a|] eqn:Fa; [| discriminate H].
  destruct (own_wide al gl (reads_upto (module_trees wasm) k) ta tf (snd a)) eqn:Hown; [| discriminate H].
  destruct (mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
                 (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat)) as [[tr o]|] eqn:Em;
    [| discriminate H].
  destruct (end_state o) as [sf|] eqn:Ee; [| discriminate H].
  destruct (allocs_ok pg al gl tf tr) eqn:Hok; [| discriminate H]. cbv beta iota in H. apply Z.leb_le in H.
  rename H into Hend. rename Hok into H.
  (* the entry of the statement's lists *)
  destruct (List.find_some _ _ Fa) as [Hin Hf]. apply Z.eqb_eq in Hf.
  destruct a as [[f' n] want]. cbn [fst snd] in Hf, Hown. subst f'.
  (* the module's start *)
  destruct (start_ok_parts wasm al Hs) as (Hsh & _).
  destruct (module_heap_start wasm al Hs) as (ta' & gl' & H0' & segs' & Ta' & Hgl' & Hg' & Hsg' & Inv & Hcn & Hz & _).
  rewrite Ta in Ta'. injection Ta' as <-. rewrite Hgl in Hgl'. injection Hgl' as <-.
  rewrite Hg in Hg'. injection Hg' as <-. rewrite Sg in Hsg'. injection Hsg' as <-.
  pose proof Inv as (HB0 & _ & HM & _).
  assert (Up : u32 (rlook glos gl) = hp) by (rewrite Hg0; apply u32_id; lia).
  assert (W0 : world hp (fun _ => False) (fun _ => []) (lay (fun _ => 0) segs) (u32 (rlook glos gl)) []).
  { rewrite Up. split; [exact Inv |]. split; [exact Hcn |].
    split; [rewrite (word_ext _ (fun _ => 0) 12); [reflexivity | intros x Hx; apply Hz; lia] |].
    intros o0 []. }
  (* the allocator's premises at each call of it *)
  assert (Hroom : forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
            al_ok uo_real (fun _ => told pg) gl [] (cev y) (cmem y) (cglo y) n0).
  { intros q np y n0 rest Hq Hy Hstk. unfold allocs_ok in H. cbv zeta in H. rewrite forallb_forall in H.
    specialize (H (q, y) Hy). cbn [fst snd] in H.
    replace (existsb (Nat.eqb q)
               (flat_map (fun c => if snd (fst (fst c)) =? al then [fst (fst (fst c))] else []) (calls tf)))
      with true in H.
    - exact (al_ok_b_ok pg gl [] y n0 rest H Hstk).
    - symmetry. apply existsb_exists. exists q. split; [| apply Nat.eqb_refl].
      apply in_flat_map. exists (q, al, np, 1%nat). split; [exact Hq |].
      cbn [fst snd]. rewrite Z.eqb_refl. left. reflexivity. }
  exists gl, segs, pg, tf, tr, o, sf.
  split; [exact Hg |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Em |].
  split; [exact Ee |]. split; [exact Hend |].
  intros qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys.
  destruct (own_wide_within wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown
              uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp (lay (fun _ => 0) segs) (rlook glos) [] (fun _ => False) (fun _ => []) W0
              d fuel [] (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) tr o sf []
              (CF0 uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp (lay (fun _ => 0) segs)
                   (rlook glos) [])
              Em (end_outst o sf Ee) Hroom qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys) as (A1 & A2 & _).
  split; [exact A1 | lia].
Qed.

(* A member of the list is a function the two computations say `true` of. *)
Lemma own_runs_e_in : forall wasm al hp asks ng d fuel k fs f c w b,
  In (f, (c, w, b)) (own_runs_e wasm al hp asks ng d fuel k fs) ->
  own_run_b wasm al hp asks ng d fuel k f = true
  /\ (b = true -> own_run_in wasm al hp asks ng d fuel k f = true).
Proof.
  intros wasm al hp asks ng d fuel k fs f c w b Hf.
  unfold own_runs_e in Hf. unfold own_run_b, own_run_in.
  destruct (own_run_pre wasm al hp ng k) as [pre|]; [| destruct Hf].
  apply in_flat_map in Hf. destruct Hf as (f0 & _ & Hf).
  destruct (own_run_e pre al asks d fuel f0) as [cwb|] eqn:E0; [| destruct Hf].
  destruct Hf as [Hf | []]. injection Hf as Ef Ecwb. subst f0 cwb.
  split.
  - unfold own_run_at. rewrite (own_run_e_n pre al asks d fuel f c w b E0). reflexivity.
  - intros Eb. rewrite E0. exact Eb.
Qed.

(* Of every function of the list `own_runs_e` computes of a list `fs` (a
   statement the tools write hands in what the kernel computed the list to be,
   with the equation): what `own_run_closed` says of it. *)
Theorem own_runs_e_chain : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall ng d fuel k fs FS,
  own_runs_e wasm al hp asks ng d fuel k fs = FS ->
  forall f c w b, In (f, (c, w, b)) FS ->
  exists gl segs pg tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm ng d fuel k fs FS E f c w b Hf. subst FS.
  exact (own_run_closed wasm al K hp Sm asks Hm ng d fuel k f
           (proj1 (own_runs_e_in wasm al hp asks ng d fuel k fs f c w b Hf))).
Qed.

(* And of those the kernel computed `true` for: every store of the function's
   own tree, in that execution, within the pages the module starts with. *)
Theorem own_runs_within : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall ng d fuel k fs FS,
  own_runs_e wasm al hp asks ng d fuel k fs = FS ->
  forall f c w, In (f, (c, w, true)) FS ->
  exists gl segs pg tf tr o sf,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ tab (module_trees wasm) f = Some tf
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ u32 (cglo sf gl) <= pg * 65536
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         hp + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= pg * 65536.
Proof.
  intros wasm al K hp Sm asks Hm ng d fuel k fs FS E f c w Hf. subst FS.
  exact (own_run_within wasm al K hp Sm asks Hm ng d fuel k f
           (proj2 (own_runs_e_in wasm al hp asks ng d fuel k fs f c w true Hf) eq_refl)).
Qed.

Print Assumptions own_run_within.
Print Assumptions own_runs_e_chain.
Print Assumptions own_runs_within.
