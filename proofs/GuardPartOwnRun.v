(* Almide trust spine — AN EXECUTION OF A FUNCTION OF THE WIDER SHAPE, COMPUTED:
   the function theorem with no premise left.

   GuardPartTrailWide.v's `own_wide_chain` is said of an execution that is
   HANDED IN: "the module's own execution of `f`, entered at a state of the
   chain and ended in a state, under the allocator's premises at each of its
   calls". It does not say there is one. Here the kernel COMPUTES one, of a
   module's own bytes, from the state the module starts in, and the theorem's
   premises are each a computation:

     told        the environment of the run: of the questions ONE FUNCTION'S OWN
                 RUN asks of it, the first five are answered `pg` and every
                 one after 2^32 - 1. The allocator's tree asks the size of
                 memory no more than five times before it would grow it
                 (GuardPartAllocGrow.v), so to the allocator memory is `pg`
                 pages and a `memory.grow` would fail. A function of the
                 shape whose own tree asks the size of memory a sixth time
                 is told 2^32 - 1 there: the theorems hold of every
                 environment, this one among them, but that answer is no
                 size of a memory (GuardPartModDiff.v's `pages`, the
                 environment the tests put against the engines; written
                 again here, that file is not of this chain).
     al_ok_b, al_ok_b_ok
                 the allocator's premises at one call (GuardPartHeapWorld.v's
                 `al_ok`), as a computation of the state the call is made in:
                 the size is classed, and when its free list is empty the
                 frontier does not wrap and the block ends within the `pg`
                 pages (no `memory.grow` is asked).
     allocs_ok   that, at every event of a trace that is a call of the
                 allocator by the tree.
     glos_of     the globals a module starts with, read of its bytes: each
                 of its first `ng` globals it defines with a constant, with
                 that constant (GuardFunction.v's `module_global`).
     own_run_b   ONE COMPUTATION of a module's bytes, its allocator `al`, the
                 lists `asks` of a statement of the fifth rule, bounds, and
                 a function `f`: the module's start is the heap's
                 (GuardPartHeapStart.v's `start_ok`); `f` is listed and its
                 tree is of the wider shape (GuardPartOwnShape.v's
                 `own_wide`, the functions that only read to a depth of `k`
                 calls); and THE MODULE'S OWN EXECUTION OF `f`
                 (GuardPartModExec.v's `mfun`, with GuardWasmRefDiff.v's
                 operators) -- FROM THE STATE THE MODULE STARTS IN: the
                 memory its data segments leave, the globals `glos_of`
                 reads, the pages its memory section starts with told by
                 the environment, every local 0 -- ENDS IN A STATE, the
                 allocator's premises holding at each of its calls of the
                 allocator.
     own_run_pre, own_run_n, own_run_at, own_runs
                 the same computation in two parts -- what does not depend
                 on the function, once -- and the functions of a list it
                 says `true` of, each with the calls of the allocator its
                 execution came to and the stores its tree holds (two
                 numbers for the tools to print: the theorem reads neither).
     own_run_closed, own_runs_closed
                 THE THEOREM. Of a module the kernel accepted the fifth
                 rule's statement for (`module_prov`), when `own_run_b`
                 computes to `true` (of each function of the list
                 `own_runs` computes): that execution ends in a state,
                 THE STATE IS ONE THE CHAIN COMES TO FROM THE MODULE'S START,
                 AND THE HEAP'S INVARIANT HOLDS IN IT with the objects of
                 the chain's list -- its base the heap's start `hp` the
                 statement of the fifth rule was written with, which the
                 frontier's global starts as (the computation asks that).
                 Nothing is assumed of the execution.

   NOT SAID:
   - that an engine runs the function so. The execution is `mfun`'s, whose
     memory is every address and whose environment is `told`. The tests of
     scripts/probe-mod-follow.sh put `mfun` against the engines on the
     bodies and the states they ran; this function with these arguments is
     one of them only when a test says so.
   - anything of another execution of `f`: other arguments (every local is
     0 here, the parameters among them), another state than the module's
     start, another environment. One execution per function is computed.
   - anything of a global the module imports, or defines with other than a
     constant, or past its first `ng`: such a global is 0 in this run (the
     heap's theorems read the frontier's alone, and `start_ok` says that one
     is defined with a constant).
   - that the memory may not grow. The environment answers the pages the
     module starts with, and no call of the allocator in the run asks for
     more (`al_ok_b`).
   - what the objects of the list are, or that the function allocated any
     (GuardPartTrailWide.v's theorem says more of them; `own_run_n` counts
     the calls of the allocator the execution came to, for the tools to
     print). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapAlloc GuardPartHeapSeq GuardPartSegs GuardPartHeapStart
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardWasmRefDiff GuardPartReal.
Import ListNotations.
Open Scope Z_scope.

(* ── the environment ── *)

Definition told (pg : Z) : orc :=
  mkO (fun _ _ => 0) (fun _ _ => 0) (fun k _ => if (k <? 5)%nat then pg else 4294967295).

(* ── the allocator's premises at a call, computed ── *)

Definition al_ok_b (pg gl : Z) (y : cst) : bool :=
  match cstk y with
  | n :: _ =>
      negb (al_over n) && al_classed uo_real (al_sz n)
      && (negb (al_head uo_real (cmem y) (al_sz n) =? 0)
          || (negb (al_wrap uo_real (cglo y gl) (al_sz n)) && negb (al_short uo_real pg (cglo y gl) (al_sz n))))
  | [] => true
  end.

Lemma al_ok_b_ok : forall pg gl path y n rest,
  al_ok_b pg gl y = true -> cstk y = n :: rest ->
  al_ok uo_real (fun _ => told pg) gl path (cev y) (cmem y) (cglo y) n.
Proof.
  intros pg gl path y n rest H Hstk. unfold al_ok_b in H. rewrite Hstk in H.
  apply andb_prop in H. destruct H as [H Hr]. apply andb_prop in H. destruct H as [Hov Hcl].
  apply negb_true_iff in Hov.
  unfold al_ok. split; [exact Hov |]. split; [exact Hcl |].
  intros Hh. apply orb_prop in Hr. destruct Hr as [Hr | Hr].
  - apply negb_true_iff in Hr. apply Z.eqb_neq in Hr. contradiction.
  - apply andb_prop in Hr. destruct Hr as [Hw Hs]. apply negb_true_iff in Hw. apply negb_true_iff in Hs.
    split; [exact Hw |]. left. exact Hs.
Qed.

(* At every event of `tr` that stands at a call of the allocator by `tf`. *)
Definition allocs_ok (pg al gl : Z) (tf : list node) (tr : trace) : bool :=
  let ap := flat_map (fun c => if snd (fst (fst c)) =? al then [fst (fst (fst c))] else []) (calls tf) in
  forallb (fun qy : nat * cst => if existsb (Nat.eqb (fst qy)) ap then al_ok_b pg gl (snd qy) else true) tr.

(* How many events of `tr` stand at a call of the allocator by `tf`. *)
Definition allocs_met (al : Z) (tf : list node) (tr : trace) : nat :=
  let ap := flat_map (fun c => if snd (fst (fst c)) =? al then [fst (fst (fst c))] else []) (calls tf) in
  length (filter (fun qy : nat * cst => existsb (Nat.eqb (fst qy)) ap) tr).

(* ── the state a module starts in, read of its bytes ── *)

Definition glos_of (wasm : list Z) (ng : nat) : list (Z * Z) :=
  flat_map (fun i => match module_global wasm (Z.of_nat i) with
                     | Some v => [(Z.of_nat i, v)]
                     | None => []
                     end) (seq 0 ng).

(* ── one computation ── *)

(* What does not depend on the function: the module's trees, the allocator's
   tree, the frontier's global, the data segments, the pages, the globals,
   and the functions that only read. `None` when the module's start is not
   the heap's, the frontier's global is not in the list as the module
   starts it, or it does not start as `hp` (the heap's start the statement of
   the fifth rule was written with). *)
Definition own_run_pre (wasm : list Z) (al hp : Z) (ng k : nat)
  : option (list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z) :=
  if start_ok wasm al then
    match tab (module_trees wasm) al, module_segs wasm, start_pages wasm with
    | Some ta, Some segs, Some pg =>
        match first_gget ta with
        | Some gl =>
            if match module_global wasm gl with
               | Some H0 => (rlook (glos_of wasm ng) gl =? H0) && (H0 =? hp)
               | None => false
               end
            then Some (module_trees wasm, ta, gl, segs, pg, glos_of wasm ng, reads_upto (module_trees wasm) k)
            else None
        | None => None
        end
    | _, _, _ => None
    end
  else None.

(* `Some (c, w)` when the computation says `true` of `f`: `c` the calls of
   the allocator the execution came to, `w` the stores the tree holds. *)
Definition own_run_n (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (al : Z) (asks : list ask) (d fuel : nat) (f : Z) : option (nat * nat) :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT f, List.find (fun a : ask => fst (fst a) =? f) asks with
      | Some tf, Some a =>
          if own_wide al gl ro ta tf (snd a)
          then match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel
                          [] f (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) with
               | Some (tr, o) =>
                   match end_state o with
                   | Some _ => if allocs_ok pg al gl tf tr then Some (allocs_met al tf tr, stores_in tf) else None
                   | None => None
                   end
               | None => None
               end
          else None
      | _, _ => None
      end
  end.

Definition own_run_at (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (al : Z) (asks : list ask) (d fuel : nat) (f : Z) : bool :=
  match own_run_n pre al asks d fuel f with Some _ => true | None => false end.

Definition own_run_b (wasm : list Z) (al hp : Z) (asks : list ask) (ng d fuel k : nat) (f : Z) : bool :=
  match own_run_pre wasm al hp ng k with
  | Some pre => own_run_at pre al asks d fuel f
  | None => false
  end.

(* The functions of `fs` the computation says `true` of, each with its two
   numbers. *)
Definition own_runs (wasm : list Z) (al hp : Z) (asks : list ask) (ng d fuel k : nat) (fs : list Z)
  : list (Z * (nat * nat)) :=
  match own_run_pre wasm al hp ng k with
  | Some pre => flat_map (fun f => match own_run_n pre al asks d fuel f with
                                   | Some cw => [(f, cw)]
                                   | None => []
                                   end) fs
  | None => []
  end.

(* The functions a module exports, each once. *)
Definition exports_once (wasm : list Z) : list Z :=
  nodup Z.eq_dec (match exported_fns wasm with Some l => l | None => [] end).

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

Theorem own_run_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall ng d fuel k f,
  own_run_b wasm al hp asks ng d fuel k f = true ->
  exists gl segs pg tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm ng d fuel k f H.
  unfold own_run_b, own_run_pre in H.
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
  unfold own_run_at, own_run_n in H.
  destruct (tab (module_trees wasm) f) as [tf|] eqn:Tf; [| discriminate H].
  destruct (List.find (fun a : ask => fst (fst a) =? f) asks) as [a|] eqn:Fa; [| discriminate H].
  destruct (own_wide al gl (reads_upto (module_trees wasm) k) ta tf (snd a)) eqn:Hown; [| discriminate H].
  destruct (mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
                 (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat)) as [[tr o]|] eqn:Em;
    [| discriminate H].
  destruct (end_state o) as [sf|] eqn:Ee; [| discriminate H].
  destruct (allocs_ok pg al gl tf tr) eqn:Hok; [| discriminate H]. clear H. rename Hok into H.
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
  (* the theorem of the shape, of this execution *)
  destruct (own_wide_chain wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown
              uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp (lay (fun _ => 0) segs) (rlook glos) [] (fun _ => False) (fun _ => []) W0
              d fuel [] (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) tr o sf []
              (CF0 uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp (lay (fun _ => 0) segs)
                   (rlook glos) [])
              Em (end_outst o sf Ee) Hroom) as (os2 & Hc2 & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp (lay (fun _ => 0) segs) (rlook glos) [] (cmem sf) (cglo sf) os2 Hc2
              (fun _ => False) (fun _ => []) W0) as (L' & F' & W').
  exists gl, segs, pg, tr, o, sf, os2, L', F'.
  split; [exact Hg |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Em |].
  split; [exact Ee |]. split; [exact Hc2 | exact W'].
Qed.

(* Of every function of the list `own_runs` computes of a list `fs`. A
   statement the tools write hands in what the kernel computed that list to
   be (`FS`, with the equation): the conclusion is then of each function of
   a list WRITTEN OUT. *)
Theorem own_runs_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall ng d fuel k fs FS,
  own_runs wasm al hp asks ng d fuel k fs = FS ->
  forall f cw, In (f, cw) FS ->
  exists gl segs pg tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (fun _ => 0) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm ng d fuel k fs FS E f cw Hf. subst FS.
  apply (own_run_closed wasm al K hp Sm asks Hm ng d fuel k f).
  unfold own_runs in Hf. unfold own_run_b.
  destruct (own_run_pre wasm al hp ng k) as [pre|]; [| destruct Hf].
  apply in_flat_map in Hf. destruct Hf as (f0 & _ & Hf).
  unfold own_run_at.
  destruct (own_run_n pre al asks d fuel f0) as [cw0|] eqn:E0; [| destruct Hf].
  destruct Hf as [Hf | []]. injection Hf as Ef _. subst f0. rewrite E0. reflexivity.
Qed.

Print Assumptions al_ok_b_ok.
Print Assumptions own_run_closed.
Print Assumptions own_runs_closed.
