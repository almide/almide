(* GuardPartRefRun.v -- AN EXECUTION THAT MEETS THE ENTRY CONDITION, COMPUTED.

   GuardPartTrailRef.v's `own_ref_chain` has a condition on the state its
   function is entered in: every parameter the function hands to the routine
   that takes a reference holds the pointer of a live object of the list.
   Nothing there says a state meets it. HERE ONE IS COMPUTED, of a module's
   own bytes, and the theorem applied to it with no premise left:

     1. from the state the module starts in (the memory its data segments
        leave, the globals its global section starts, the pages its memory
        section starts with) THE MODULE'S OWN ALLOCATOR is run for a block of
        `n0` bytes -- a step of the chain (`CFAlloc`), under the allocator's
        premises computed at that state; it answers a pointer `r`, and the
        chain's list is one live object at `r`;
     2. the function `f` is entered WITH `r` IN EVERY PARAMETER (every other
        local 0), in the memory and the globals the allocator left: the entry
        condition holds, the object at `r` being the list;
     3. the module's own execution of `f` from there ends in a state, the
        allocator's premises holding at each of its calls of the allocator and
        the count word below the largest at each of its calls of the routine
        that takes a reference -- each computed along the execution's events.

   `ref_run_b` computes all of it, that the tree HOLDS a call of the routine
   that takes a reference (a tree without one is GuardPartOwnRun.v's), and
   that it is `own_ref` with the list the fifth rule's analysis gives its
   calls (`ref_list`, checked by `targs_ok`). `ref_run_closed`: then the state `f` ends in is one the chain
   comes to from the module's start, and the heap's invariant holds in it.

   NOT SAID. That a caller of the module hands `f` such a pointer (the
   execution is one this file builds: an allocation, then the call); anything
   of another execution of `f` (other arguments -- a parameter that is no
   pointer is `r` here too --, another state, another size than `n0`); that
   an engine runs it so (the execution is `mfun`'s; the tests of
   scripts/probe-mod-follow.sh are what put `mfun` against the engines);
   everything GuardPartOwnRun.v does not say of the module's start. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapAlloc GuardPartHeapSeq GuardPartSegs GuardPartHeapStart GuardPartInc
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardPartTrailRef GuardWasmRefDiff GuardPartReal GuardPartOwnRun.
Import ListNotations.
Open Scope Z_scope.

(* ── the list to ask, of the analysis ── *)

(* At a call: what the analysis knows of each operand. *)
Definition note_ops (n : node) (a : ast) : option (list fact) :=
  Some (match n with
        | NCall q _ np _ => map (fun k => (q, k, nth k (astk a) None)) (seq 0 np)
        | _ => []
        end).

(* The list `ref_args` reads off the fifth rule's analysis of the tree, run
   with the summaries `Sm` and the loop bound `K`. A proposal: `targs_ok`
   checks it. *)
Definition ref_list (al : Z) (K : nat) (Sm : list entry) (ics : list Z) (tf : list node) (n : nat)
  : list (Z * nat * list src) :=
  match seqa (an1 al (sm_of Sm) K note_ops) tf (init n) with
  | Some (_, _, _, fs) => ref_args ics tf fs
  | None => []
  end.

(* ── the count word at each call of the routine, computed ── *)

(* At every event of `tr` that stands at a call by `tf` of a function of
   `ics`: the count word at the operand on top is below the largest. *)
Definition incs_ok (ics : list Z) (tf : list node) (tr : trace) : bool :=
  let ip := flat_map (fun c => if existsb (Z.eqb (snd (fst (fst c)))) ics then [fst (fst (fst c))] else [])
                     (calls tf) in
  forallb (fun qy : nat * cst =>
             if existsb (Nat.eqb (fst qy)) ip
             then match cstk (snd qy) with
                  | v :: _ => word (cmem (snd qy)) (u32 v) <? 4294967295
                  | [] => true
                  end
             else true) tr.

(* How many events of `tr` stand at such a call. *)
Definition incs_met (ics : list Z) (tf : list node) (tr : trace) : nat :=
  let ip := flat_map (fun c => if existsb (Z.eqb (snd (fst (fst c)))) ics then [fst (fst (fst c))] else [])
                     (calls tf) in
  length (filter (fun qy : nat * cst => existsb (Nat.eqb (fst qy)) ip) tr).

(* Every parameter the list names is one of the function's `n`. *)
Definition pars_in (n : nat) (argw : list (Z * nat * list src)) : bool :=
  forallb (fun e => forallb (fun r => match r with SParam i => (i <? n)%nat | _ => true end) (snd e)) argw.

Lemma floc_rep : forall n r i, (i < n)%nat -> floc n (repeat r n) (Z.of_nat i) = r.
Proof.
  intros n r i Hi. unfold floc.
  replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat n)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  rewrite Nat2Z.id.
  apply nth_error_nth. apply nth_error_repeat. lia.
Qed.

(* ── one computation ── *)

(* `Some (c, a)` when the computation says `true` of `f`: `c` the calls of
   the routine that takes a reference the execution came to, `a` its calls of
   the allocator. `pre`: GuardPartOwnRun.v's `own_run_pre`. `ics`: the
   functions asked of (each with the routine's body: `ref_run_b` takes those
   of the module). `n0`: the bytes asked of the allocator first. *)
Definition ref_run_n (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (ics : list Z) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) (n0 : Z) (d fuel : nat) (f : Z)
  : option (nat * nat) :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT f, List.find (fun a : ask => fst (fst a) =? f) asks with
      | Some tf, Some a =>
          (* asked first, of the tree alone: the analysis is run for a tree that holds such a call only *)
          if existsb (fun c => existsb (Z.eqb (snd (fst (fst c)))) ics) (calls tf)
          then
            let n := snd (fst a) in
            let argw := ref_list al K Sm ics tf n in
            if own_ref al gl ro ics ta tf (snd a) argw && targs_ok (tab MT) al K Sm f n argw && pars_in n argw
               && al_ok_b pg gl (mkC (fun _ => 0) [n0] (lay (fun _ => 0) segs) (rlook glos) 0%nat)
            then match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
                            (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) with
                 | Some (_, o1) =>
                     match end_state o1 with
                     | Some s1 =>
                         match cstk s1 with
                         | r :: _ =>
                             match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
                                        (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) with
                             | Some (tr, o) =>
                                 match end_state o with
                                 | Some _ => if allocs_ok pg al gl tf tr && incs_ok ics tf tr
                                             then Some (incs_met ics tf tr, allocs_met al tf tr)
                                             else None
                                 | None => None
                                 end
                             | None => None
                             end
                         | [] => None
                         end
                     | None => None
                     end
                 | None => None
                 end
            else None
          else None
      | _, _ => None
      end
  end.

(* The functions of the module with the body of the routine that takes a
   reference. *)
Definition refs_of (wasm : list Z) : list Z :=
  filter (inc_shape (module_trees wasm)) (map fst (module_trees wasm)).

Definition ref_run_b (wasm : list Z) (al : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) (n0 : Z)
  (ng d fuel k : nat) (f : Z) : bool :=
  match own_run_pre wasm al hp ng k with
  | Some pre => match ref_run_n pre (refs_of wasm) al K Sm asks n0 d fuel f with Some _ => true | None => false end
  | None => false
  end.

(* The functions of `fs` the computation says `true` of, each with its two
   numbers. *)
Definition ref_runs (wasm : list Z) (al : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) (n0 : Z)
  (ng d fuel k : nat) (fs : list Z) : list (Z * (nat * nat)) :=
  match own_run_pre wasm al hp ng k with
  | Some pre =>
      let ics := refs_of wasm in
      flat_map (fun f => match ref_run_n pre ics al K Sm asks n0 d fuel f with
                         | Some cw => [(f, cw)]
                         | None => []
                         end) fs
  | None => []
  end.

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

Theorem ref_run_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall n0 ng d fuel k f,
  ref_run_b wasm al K hp Sm asks n0 ng d fuel k f = true ->
  exists gl segs pg n tr1 o1 s1 r rest tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    (* the allocator, run from the module's start for `n0` bytes, answers `r` *)
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
            (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr1, o1)
    /\ end_state o1 = Some s1 /\ cstk s1 = r :: rest
    (* `f`, entered with `r` in each of its `n` parameters, ends in a state *)
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    (* a state of the chain from the module's start, the heap's invariant in it *)
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm n0 ng d fuel k f H.
  unfold ref_run_b, own_run_pre in H.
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
  unfold ref_run_n in H.
  destruct (tab (module_trees wasm) f) as [tf|] eqn:Tf; [| discriminate H].
  destruct (List.find (fun a : ask => fst (fst a) =? f) asks) as [a|] eqn:Fa; [| discriminate H].
  destruct (List.find_some _ _ Fa) as [Hin Hf]. apply Z.eqb_eq in Hf.
  destruct a as [[f' n] want]. cbn [fst snd] in Hf, H. subst f'.
  set (mem0 := lay (fun _ => 0) segs) in *.
  set (ics := refs_of wasm) in *.
  set (argw := ref_list al K Sm ics tf n) in *.
  destruct (existsb (fun c => existsb (Z.eqb (snd (fst (fst c)))) ics) (calls tf)); [| discriminate H].
  cbv zeta in H. fold argw in H.
  destruct (own_ref al gl (reads_upto (module_trees wasm) k) ics ta tf want argw
            && targs_ok (tab (module_trees wasm)) al K Sm f n argw && pars_in n argw
            && al_ok_b pg gl (mkC (fun _ => 0) [n0] mem0 (rlook glos) 0%nat)) eqn:Hchk; [| discriminate H].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hal0].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hpars].
  apply andb_prop in Hchk. destruct Hchk as [Hown Hargs].
  destruct (mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
                 (mkC (floc 1 [n0]) [] mem0 (rlook glos) 0%nat)) as [[tr1 o1]|] eqn:Em1; [| discriminate H].
  destruct (end_state o1) as [s1|] eqn:Ee1; [| discriminate H].
  destruct (cstk s1) as [|r rest] eqn:Es1; [discriminate H |].
  destruct (mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
                 (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat)) as [[tr o]|] eqn:Em; [| discriminate H].
  destruct (end_state o) as [sf|] eqn:Ee; [| discriminate H].
  destruct (allocs_ok pg al gl tf tr && incs_ok ics tf tr) eqn:Hok; [| discriminate H]. clear H.
  apply andb_prop in Hok. destruct Hok as [Hok Hinc].
  (* the module's start *)
  destruct (start_ok_parts wasm al Hs) as (Hsh & _).
  destruct (module_heap_start wasm al Hs) as (ta' & gl' & H0' & segs' & Ta' & Hgl' & Hg' & Hsg' & Inv & Hcn & Hz & _).
  rewrite Ta in Ta'. injection Ta' as <-. rewrite Hgl in Hgl'. injection Hgl' as <-.
  rewrite Hg in Hg'. injection Hg' as <-. rewrite Sg in Hsg'. injection Hsg' as <-.
  pose proof Inv as (HB0 & _ & HM & _).
  assert (Up : u32 (rlook glos gl) = hp) by (rewrite Hg0; apply u32_id; lia).
  assert (W0 : world hp (fun _ => False) (fun _ => []) mem0 (u32 (rlook glos gl)) []).
  { rewrite Up. split; [exact Inv |]. split; [exact Hcn |].
    split; [rewrite (word_ext _ (fun _ => 0) 12); [reflexivity | intros x Hx; apply Hz; lia] |].
    intros o0 []. }
  (* the allocator's call from the module's start: a step of the chain *)
  set (os1 := [OBytes r (bytes_at (cmem s1) r (Z.to_nat (u32 n0)))]).
  assert (Hc1 : calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp mem0 (rlook glos) []
                  (cmem s1) (cglo s1) os1).
  { apply (CFAlloc uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp mem0 (rlook glos) []
             mem0 (rlook glos) [] [] 0%nat n0 s1 r rest
             (CF0 uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp mem0 (rlook glos) []) Hsh).
    - exists (S d), fuel, tr1, o1. split; [exact Em1 | exact Ee1].
    - exact Es1.
    - exact (al_ok_b_ok pg gl [] (mkC (fun _ => 0) [n0] mem0 (rlook glos) 0%nat) n0 [] Hal0 eq_refl). }
  (* the allocator's premises at each call of it by `f` *)
  assert (Hroom : forall q np y n1 rest1, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n1 :: rest1 ->
            al_ok uo_real (fun _ => told pg) gl [] (cev y) (cmem y) (cglo y) n1).
  { intros q np y n1 rest1 Hq Hy Hstk. unfold allocs_ok in Hok. cbv zeta in Hok. rewrite forallb_forall in Hok.
    specialize (Hok (q, y) Hy). cbn [fst snd] in Hok.
    replace (existsb (Nat.eqb q)
               (flat_map (fun c => if snd (fst (fst c)) =? al then [fst (fst (fst c))] else []) (calls tf)))
      with true in Hok.
    - exact (al_ok_b_ok pg gl [] y n1 rest1 Hok Hstk).
    - symmetry. apply existsb_exists. exists q. split; [| apply Nat.eqb_refl].
      apply in_flat_map. exists (q, al, np, 1%nat). split; [exact Hq |].
      cbn [fst snd]. rewrite Z.eqb_refl. left. reflexivity. }
  (* THE ENTRY CONDITION: every parameter the list names holds `r`, the pointer of the list's one object *)
  assert (Hentry : forall q l i, In (q, 0%nat, l) argw -> In (SParam i) l ->
            exists o0, In o0 os1 /\ olive o0 = true
                       /\ optr o0 = cloc (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) (Z.of_nat i)).
  { intros q l i Hl Hi. unfold pars_in in Hpars. rewrite forallb_forall in Hpars.
    specialize (Hpars (q, 0%nat, l) Hl). cbn [snd] in Hpars. rewrite forallb_forall in Hpars.
    specialize (Hpars (SParam i) Hi). cbv beta iota in Hpars. apply Nat.ltb_lt in Hpars.
    exists (OBytes r (bytes_at (cmem s1) r (Z.to_nat (u32 n0)))). split; [left; reflexivity |].
    split; [reflexivity |]. cbn [optr cloc]. symmetry. apply floc_rep. exact Hpars. }
  (* the count word at each call of the routine that takes a reference *)
  assert (Hcount : forall q x y v rest1, In (q, x, 1%nat, 0%nat) (calls tf) -> In x ics -> In (q, y) tr ->
            cstk y = v :: rest1 -> word (cmem y) (u32 v) < 4294967295).
  { intros q x y v rest1 Hq Hx Hy Hstk. unfold incs_ok in Hinc. cbv zeta in Hinc. rewrite forallb_forall in Hinc.
    specialize (Hinc (q, y) Hy). cbn [fst snd] in Hinc.
    replace (existsb (Nat.eqb q)
               (flat_map (fun c => if existsb (Z.eqb (snd (fst (fst c)))) ics then [fst (fst (fst c))] else [])
                         (calls tf)))
      with true in Hinc.
    - rewrite Hstk in Hinc. apply Z.ltb_lt in Hinc. exact Hinc.
    - symmetry. apply existsb_exists. exists q. split; [| apply Nat.eqb_refl].
      apply in_flat_map. exists (q, x, 1%nat, 0%nat). split; [exact Hq |].
      cbn [fst snd].
      replace (existsb (Z.eqb x) ics) with true
        by (symmetry; apply existsb_exists; exists x; split; [exact Hx | apply Z.eqb_refl]).
      left. reflexivity. }
  assert (Hics : forallb (inc_shape (module_trees wasm)) ics = true).
  { apply forallb_forall. intros x Hx. unfold ics, refs_of in Hx. apply filter_In in Hx. exact (proj2 Hx). }
  (* the theorem of the shape, of this execution *)
  destruct (own_ref_chain wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown
              uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp mem0 (rlook glos) [] (fun _ => False) (fun _ => []) W0
              d fuel [] (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) tr o sf os1
              Hc1 Em (end_outst o sf Ee) Hroom Hentry Hcount) as (os2 & Hc2 & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp mem0 (rlook glos) [] (cmem sf) (cglo sf) os2 Hc2
              (fun _ => False) (fun _ => []) W0) as (L' & F' & W').
  exists gl, segs, pg, n, tr1, o1, s1, r, rest, tr, o, sf, os2, L', F'.
  split; [exact Hg |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Em1 |].
  split; [exact Ee1 |]. split; [exact Es1 |]. split; [exact Em |]. split; [exact Ee |].
  split; [exact Hc2 | exact W'].
Qed.

(* Of every function of the list `ref_runs` computes of a list `fs`. *)
Theorem ref_runs_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall n0 ng d fuel k fs FS,
  ref_runs wasm al K hp Sm asks n0 ng d fuel k fs = FS ->
  forall f cw, In (f, cw) FS ->
  exists gl segs pg n tr1 o1 s1 r rest tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
            (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr1, o1)
    /\ end_state o1 = Some s1 /\ cstk s1 = r :: rest
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [] f
            (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm n0 ng d fuel k fs FS E f cw Hf. subst FS.
  apply (ref_run_closed wasm al K hp Sm asks Hm n0 ng d fuel k f).
  unfold ref_runs in Hf. unfold ref_run_b.
  destruct (own_run_pre wasm al hp ng k) as [pre|]; [| destruct Hf].
  cbv zeta in Hf. apply in_flat_map in Hf. destruct Hf as (f0 & _ & Hf).
  destruct (ref_run_n pre (refs_of wasm) al K Sm asks n0 d fuel f0) as [cw0|] eqn:E0; [| destruct Hf].
  destruct Hf as [Hf | []]. injection Hf as Ef _. subst f0. rewrite E0. reflexivity.
Qed.

Print Assumptions floc_rep.
Print Assumptions ref_run_closed.
Print Assumptions ref_runs_closed.
