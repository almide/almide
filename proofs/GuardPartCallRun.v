(* GuardPartCallRun.v -- A CALLER'S EXECUTION THROUGH ITS CALLEE, COMPUTED.

   GuardPartTrailCall.v's `own_call_chain` is of a function that calls
   functions of the entry-condition shape, and has premises: the caller's own
   entry condition, the allocator's premises and the count word's at every
   call in both functions, the floors under the heap's base. HERE ALL OF THEM
   ARE COMPUTED, of a module's own bytes, for one execution this file builds
   (as GuardPartRefRun.v builds one for a single function):

     1. from the state the module starts in THE MODULE'S OWN ALLOCATOR is run
        for a block of `n0` bytes; it answers a pointer `r`, and the chain's
        list is one live object at `r`;
     2. the caller `g` is entered WITH `r` IN EVERY PARAMETER (every other
        local 0), in the memory and the globals the allocator left: every
        parameter its list names holds the pointer of that live object, and
        every CONSTANT its list names is computed to lie under the floor of
        every reference routine (a global no body sets);
     3. the module's own execution of `g` from there ends in a state; along
        its events are computed the allocator's premises at each call of the
        allocator, the count word at each call of a reference routine on a
        pointer not under its floor -- AND THE SAME ALONG THE EVENTS OF EACH
        CALLED FUNCTION'S OWN EXECUTION, run again from the state the caller
        stood in at the call.

   `call_run_b` computes all of it, and that the tree is `own_call` with the
   called functions `callees_of` finds (each `callee_ok`) and the list
   `call_list` reads off the fifth rule's analysis. `call_run_closed`: then
   the state `g` ends in is one the chain comes to from the module's start,
   and the heap's invariant holds in it. NO PREMISE IS LEFT, and none was
   ever asked of the state the called function is entered in.

   NOT SAID. That a caller of the module hands `g` such a pointer (the
   execution is one this file builds); anything of another execution of `g`;
   that an engine runs it so; everything GuardPartTrailCall.v and
   GuardPartRefRun.v do not say. AND NOT THAT THE THEOREM'S DERIVATION AT A
   CALL HAD ANYTHING TO DERIVE: a called function of the shape that holds no
   call of a reference routine names NO parameter in its entry condition,
   and at a call of such a function the condition is empty. Whether an
   execution listed here came to a call whose callee's condition names a
   parameter is counted by GuardPartCallCount.v (numbers, nothing proved). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapAlloc GuardPartHeapSeq GuardPartSegs GuardPartHeapStart GuardPartInc
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardPartTrailRef GuardPartTrailCall GuardWasmRefDiff GuardPartReal GuardPartOwnRun
  GuardPartRefRun.
From AlmideTrust Require GuardPartStrictGrow GuardPartResv.
Import ListNotations.
Open Scope Z_scope.

(* The scrutinee at the head of a hypothesis `match e with ... end = _`:
   one case goes on, the other is no answer. *)
Local Tactic Notation "scrut_of_head" hyp(H) "as" simple_intropattern(p) "eqn" ":" ident(E) :=
  lazymatch type of H with
  | (match ?e with _ => _ end) = _ => destruct e as p eqn:E; [| discriminate H]
  end.

(* ── the lists to ask, of the analysis ── *)

(* Read off what the analysis wrote down at the calls (`facts`: GuardPartRefRun.v's
   `note_ops`): of each call of a reference routine the operand on top, of
   each call of a function of `fs` the operands at its named parameters --
   each with its sources, when all are parameters or constants. A proposal:
   `targs_ok` checks the list, `own_call` asks it at each such call. *)
Definition call_args (ics : list Z) (fs : list (Z * list nat)) (tg : list node) (facts : list fact)
  : list (Z * nat * list src) :=
  flat_map (fun c : nat * Z * nat * nat =>
              let q := fst (fst (fst c)) in
              let x := snd (fst (fst c)) in
              let np := snd (fst c) in
              let ask := fun k : nat =>
                           match List.find (fun f : fact => Nat.eqb (fst (fst f)) q && Nat.eqb (snd (fst f)) k)
                                           facts with
                           | Some (_, _, Some l) => if pc_all l then [(Z.of_nat q, k, l)] else []
                           | _ => []
                           end in
              match List.find (fun e : Z * list nat => fst e =? x) fs with
              | Some e => flat_map (fun i => if (i <? np)%nat then ask (np - 1 - i)%nat else []) (snd e)
              | None => if existsb (Z.eqb x) ics then ask 0%nat else []
              end) (calls tg).

Definition call_list (al : Z) (K : nat) (Sm : list entry) (ics : list Z) (fs : list (Z * list nat))
  (tg : list node) (n : nat) : list (Z * nat * list src) :=
  match seqa (an1 al (sm_of Sm) K note_ops) tg (init n) with
  | Some (_, _, _, facts) => call_args ics fs tg facts
  | None => []
  end.

(* The functions the tree calls that are none of the allocator, a function
   that only reads, a reference routine -- each with the list its own
   analysis gives its reference routine's operands. A proposal: `callee_ok`
   checks each. *)
Definition callees_of (MT : list (Z * list node)) (al : Z) (K : nat) (Sm : list entry) (asks : list ask)
  (ro ics : list Z) (tg : list node) : list (Z * list (Z * nat * list src)) :=
  flat_map (fun x => if (x =? al) || existsb (Z.eqb x) ro || existsb (Z.eqb x) ics then []
                     else match tab MT x, List.find (fun a : ask => fst (fst a) =? x) asks with
                          | Some tc, Some a => [(x, ref_list al K Sm ics tc (snd (fst a)))]
                          | _, _ => []
                          end)
           (nodup Z.eq_dec (map (fun c : nat * Z * nat * nat => snd (fst (fst c))) (calls tg))).

(* ── the floors, computed ── *)

(* The global a reference routine tests a pointer against: the first its
   tree reads. *)
Definition floor_g (MT : list (Z * list node)) (x : Z) : option Z :=
  match tab MT x with
  | Some td => first_gget td
  | None => None
  end.

Lemma floor_g_of : forall wasm x gi,
  floor_g (module_trees wasm) x = Some gi <-> GuardPartStrictGrow.floor_of wasm x gi.
Proof.
  intros wasm x gi. unfold floor_g, GuardPartStrictGrow.floor_of. split.
  - intros H. destruct (tab (module_trees wasm) x) as [td|]; [| discriminate H]. exists td. split; [reflexivity | exact H].
  - intros (td & T & G). rewrite T. exact G.
Qed.

(* `v` is under the floor of every routine of `ics`, each floor a global no
   body of the module sets. *)
Definition below_all (MT : list (Z * list node)) (ics : list Z) (glo : Z -> Z) (v : Z) : bool :=
  forallb (fun x => match floor_g MT x with
                    | Some gi => never_sets MT gi && (u32 v <? u32 (glo gi))
                    | None => false
                    end) ics.

Lemma below_all_okv : forall wasm ics glo os1 v,
  below_all (module_trees wasm) ics glo v = true -> okv wasm ics glo os1 v.
Proof.
  intros wasm ics glo os1 v H. right. intros x Hx. unfold below_all in H. rewrite forallb_forall in H.
  specialize (H x Hx). destruct (floor_g (module_trees wasm) x) as [gi|] eqn:Ef; [| discriminate H].
  apply andb_prop in H. destruct H as [H1 H2].
  exists gi. split; [apply floor_g_of; exact Ef |]. split; [exact H1 | exact H2].
Qed.

(* Every floor is at or under `hp`. *)
Definition floors_low (MT : list (Z * list node)) (ics : list Z) (glo : Z -> Z) (hp : Z) : bool :=
  forallb (fun x => match floor_g MT x with
                    | Some gi => u32 (glo gi) <=? hp
                    | None => true
                    end) ics.

Lemma floors_low_ok : forall wasm ics glo hp, floors_low (module_trees wasm) ics glo hp = true ->
  forall x gi, In x ics -> GuardPartStrictGrow.floor_of wasm x gi -> u32 (glo gi) <= hp.
Proof.
  intros wasm ics glo hp H x gi Hx Hfl. unfold floors_low in H. rewrite forallb_forall in H. specialize (H x Hx).
  rewrite (proj2 (floor_g_of wasm x gi) Hfl) in H. apply Z.leb_le in H. exact H.
Qed.

(* ── the premises along an execution's events, computed ── *)

(* The allocator's premises at each call of the allocator by `tf`. *)
Lemma allocs_ok_ok : forall pg al gl tf tr, allocs_ok pg al gl tf tr = true ->
  forall path q np y n1 rest1, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n1 :: rest1 ->
    al_ok uo_real (fun _ => told pg) gl path (cev y) (cmem y) (cglo y) n1.
Proof.
  intros pg al gl tf tr Hok path q np y n1 rest1 Hq Hy Hstk.
  unfold allocs_ok in Hok. cbv zeta in Hok. rewrite forallb_forall in Hok.
  specialize (Hok (q, y) Hy). cbn [fst snd] in Hok.
  replace (existsb (Nat.eqb q)
             (flat_map (fun c => if snd (fst (fst c)) =? al then [fst (fst (fst c))] else []) (calls tf)))
    with true in Hok.
  - exact (al_ok_b_ok pg gl path y n1 rest1 Hok Hstk).
  - symmetry. apply existsb_exists. exists q. split; [| apply Nat.eqb_refl].
    apply in_flat_map. exists (q, al, np, 1%nat). split; [exact Hq |].
    cbn [fst snd]. rewrite Z.eqb_refl. left. reflexivity.
Qed.

(* At every event of `tr` at a call by `tc` of a function of `ics`: the
   operand on top is under that routine's floor, or the count word there is
   below the largest. *)
Definition incs_okf (MT : list (Z * list node)) (ics : list Z) (glo : Z -> Z) (tc : list node) (tr : trace)
  : bool :=
  forallb (fun qy : nat * cst =>
             forallb (fun c : nat * Z * nat * nat =>
                        if Nat.eqb (fst (fst (fst c))) (fst qy) && existsb (Z.eqb (snd (fst (fst c)))) ics
                        then match cstk (snd qy) with
                             | v :: _ =>
                                 match floor_g MT (snd (fst (fst c))) with
                                 | Some gi => (u32 v <? u32 (glo gi)) || (word (cmem (snd qy)) (u32 v) <? 4294967295)
                                 | None => word (cmem (snd qy)) (u32 v) <? 4294967295
                                 end
                             | [] => true
                             end
                        else true) (calls tc)) tr.

Lemma incs_okf_ok : forall wasm ics glo tc tr, incs_okf (module_trees wasm) ics glo tc tr = true ->
  forall q x np nr y v rest, In (q, x, np, nr) (calls tc) -> In x ics -> In (q, y) tr -> cstk y = v :: rest ->
    (forall gi, GuardPartStrictGrow.floor_of wasm x gi -> GuardPartResv.rv_below glo gi v = false) ->
    word (cmem y) (u32 v) < 4294967295.
Proof.
  intros wasm ics glo tc tr H q x np nr y v rest Hq Hx Hy Hstk Hnb.
  unfold incs_okf in H. rewrite forallb_forall in H. specialize (H (q, y) Hy). cbn [fst snd] in H.
  rewrite forallb_forall in H. specialize (H (q, x, np, nr) Hq). cbn [fst snd] in H.
  rewrite Nat.eqb_refl in H.
  replace (existsb (Z.eqb x) ics) with true in H
    by (symmetry; apply existsb_exists; exists x; split; [exact Hx | apply Z.eqb_refl]).
  cbn [andb] in H. rewrite Hstk in H.
  destruct (floor_g (module_trees wasm) x) as [gi|] eqn:Ef.
  - apply orb_prop in H. destruct H as [H | H].
    + exfalso. pose proof (Hnb gi (proj1 (floor_g_of wasm x gi) Ef)) as Hf.
      unfold GuardPartResv.rv_below in Hf. rewrite H in Hf. discriminate Hf.
    + apply Z.ltb_lt in H. exact H.
  - apply Z.ltb_lt in H. exact H.
Qed.

(* At every event of `tr` at a call by `tg` of a function of `fids`: that
   function's own execution from the state the caller stood in -- run again
   -- and, along ITS events, the allocator's premises and the count word. *)
Definition inner_ok (MT : list (Z * list node)) (pg al gl : Z) (ics fids : list Z) (glo : Z -> Z)
  (tg : list node) (d fuel : nat) (tr : trace) : bool :=
  forallb (fun qy : nat * cst =>
             forallb (fun c : nat * Z * nat * nat =>
                        if Nat.eqb (fst (fst (fst c))) (fst qy) && existsb (Z.eqb (snd (fst (fst c)))) fids
                        then match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel
                                        [cev (snd qy)] (snd (fst (fst c)))
                                        (GuardPartModExec.frame (snd (fst c)) (snd qy)),
                                   tab MT (snd (fst (fst c))) with
                             | Some (tr', _), Some tc => allocs_ok pg al gl tc tr' && incs_okf MT ics glo tc tr'
                             | _, _ => true
                             end
                        else true) (calls tg)) tr.

Lemma inner_ok_ok : forall wasm pg al gl ics fids glo tg d fuel tr,
  inner_ok (module_trees wasm) pg al gl ics fids glo tg d fuel tr = true ->
  forall q c np nr y tr' o' tc, In (q, c, np, nr) (calls tg) -> In c fids -> In (q, y) tr ->
    mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [cev y] c
         (GuardPartModExec.frame np y) = Some (tr', o') ->
    tab (module_trees wasm) c = Some tc ->
    allocs_ok pg al gl tc tr' = true /\ incs_okf (module_trees wasm) ics glo tc tr' = true.
Proof.
  intros wasm pg al gl ics fids glo tg d fuel tr H q c np nr y tr' o' tc Hq Hc Hy Ef Tc.
  unfold inner_ok in H. rewrite forallb_forall in H. specialize (H (q, y) Hy). cbn [fst snd] in H.
  rewrite forallb_forall in H. specialize (H (q, c, np, nr) Hq). cbn [fst snd] in H.
  rewrite Nat.eqb_refl in H.
  replace (existsb (Z.eqb c) fids) with true in H
    by (symmetry; apply existsb_exists; exists c; split; [exact Hc | apply Z.eqb_refl]).
  cbn [andb] in H. rewrite Ef, Tc in H. apply andb_prop in H. exact H.
Qed.

(* How many events of `tr` stand at a call by `tg` of a function of `fids`. *)
Definition calls_met (fids : list Z) (tg : list node) (tr : trace) : nat :=
  let cp := flat_map (fun c : nat * Z * nat * nat =>
                        if existsb (Z.eqb (snd (fst (fst c)))) fids then [fst (fst (fst c))] else []) (calls tg) in
  length (filter (fun qy : nat * cst => existsb (Nat.eqb (fst qy)) cp) tr).

(* Every constant the list names is under every floor. *)
Definition consts_low (MT : list (Z * list node)) (ics : list Z) (glo : Z -> Z) (argw : list (Z * nat * list src))
  : bool :=
  forallb (fun e : Z * nat * list src =>
             forallb (fun r => match r with SConst c => below_all MT ics glo c | _ => true end) (snd e)) argw.

(* ── one computation ── *)

(* `Some (c, i, a)` when the computation says `true` of `g`: `c` the calls of
   a function of the entry-condition shape the execution came to, `i` its own
   calls of a reference routine, `a` its own calls of the allocator. `pre`:
   GuardPartOwnRun.v's `own_run_pre`. `ics`: the reference routines. `n0`:
   the bytes asked of the allocator first. *)
Definition call_run_n (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (ics : list Z) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) (n0 : Z) (d fuel : nat) (g : Z)
  : option (nat * nat * nat) :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT g with
      | Some tg =>
          match List.find (fun a : ask => fst (fst a) =? g) asks with
          | Some a =>
              if match callees_of MT al K Sm asks ro ics tg with [] => false | _ :: _ => true end
              then
                if own_call al gl ro ics
                     (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e)))
                          (callees_of MT al K Sm asks ro ics tg))
                     ta tg (snd a)
                     (call_list al K Sm ics
                        (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e)))
                             (callees_of MT al K Sm asks ro ics tg)) tg (snd (fst a)))
                   && targs_ok (tab MT) al K Sm g (snd (fst a))
                        (call_list al K Sm ics
                           (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e)))
                                (callees_of MT al K Sm asks ro ics tg)) tg (snd (fst a)))
                   && forallb (callee_ok MT al gl ro ics ta K Sm asks) (callees_of MT al K Sm asks ro ics tg)
                   && pars_in (snd (fst a))
                        (call_list al K Sm ics
                           (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e)))
                                (callees_of MT al K Sm asks ro ics tg)) tg (snd (fst a)))
                   && consts_low MT ics (rlook glos)
                        (call_list al K Sm ics
                           (map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e)))
                                (callees_of MT al K Sm asks ro ics tg)) tg (snd (fst a)))
                   && floors_low MT ics (rlook glos) (rlook glos gl)
                   && al_ok_b pg gl (mkC (fun _ => 0) [n0] (lay (fun _ => 0) segs) (rlook glos) 0%nat)
                then
                  match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
                             (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook glos) 0%nat) with
                  | Some (_, o1) =>
                      match end_state o1 with
                      | Some s1 =>
                          match cstk s1 with
                          | r :: _ =>
                              match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S (S d)) fuel
                                         [] g (mkC (floc (snd (fst a)) (repeat r (snd (fst a)))) [] (cmem s1)
                                                   (cglo s1) 0%nat) with
                              | Some (tr, o) =>
                                  match end_state o with
                                  | Some _ =>
                                      if allocs_ok pg al gl tg tr && incs_okf MT ics (rlook glos) tg tr
                                         && inner_ok MT pg al gl ics
                                              (map fst (callees_of MT al K Sm asks ro ics tg)) (rlook glos) tg d fuel tr
                                      then Some (calls_met (map fst (callees_of MT al K Sm asks ro ics tg)) tg tr,
                                                 incs_met ics tg tr, allocs_met al tg tr)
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
          | None => None
          end
      | None => None
      end
  end.

Definition call_run_b (wasm : list Z) (al : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) (n0 : Z)
  (ng d fuel k : nat) (g : Z) : bool :=
  match own_run_pre wasm al hp ng k with
  | Some pre => match call_run_n pre (refs_of wasm) al K Sm asks n0 d fuel g with Some _ => true | None => false end
  | None => false
  end.

(* Asked first, of the tree alone -- the analyses of the called functions are
   run for such a tree only (`call_runs`; nothing rests on it): it asks no
   `memory.grow`, no two calls of it stand at one byte, every writing
   instruction of it is a `global.set` of another global than the frontier's
   or a store the statement lists as into a block of a constant size, and it
   holds a call of a function that is none of the allocator, a function that
   only reads, a reference routine. *)
Definition call_cand (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (ics : list Z) (al : Z) (asks : list ask) (g : Z) : bool :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT g, List.find (fun a : ask => fst (fst a) =? g) asks with
      | Some tg, Some a =>
          negb (lone_grow tg) && calls_once tg
          && forallb (fun qi => match snd qi with
                                | QGSet g0 => negb (g0 =? gl)
                                | _ => own_store (snd a) qi
                                end) (plains tg)
          && existsb (fun c : nat * Z * nat * nat =>
                        negb ((snd (fst (fst c)) =? al) || existsb (Z.eqb (snd (fst (fst c)))) ro
                              || existsb (Z.eqb (snd (fst (fst c)))) ics)) (calls tg)
      | _, _ => false
      end
  end.

(* The functions of `gs` the computation says `true` of, each with its three
   numbers. *)
Definition call_runs (wasm : list Z) (al : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) (n0 : Z)
  (ng d fuel k : nat) (gs : list Z) : list (Z * (nat * nat * nat)) :=
  match own_run_pre wasm al hp ng k with
  | Some pre =>
      flat_map (fun g => if call_cand pre (refs_of wasm) al asks g
                         then match call_run_n pre (refs_of wasm) al K Sm asks n0 d fuel g with
                              | Some cw => [(g, cw)]
                              | None => []
                              end
                         else []) gs
  | None => []
  end.

(* The functions of `gs` asked (`call_cand`): how many, and how many of them
   the module exports -- numbers beside the list, nothing proved of them. *)
Definition call_asked (wasm : list Z) (al hp : Z) (asks : list ask) (ng k : nat) (gs : list Z) : nat * nat :=
  match own_run_pre wasm al hp ng k with
  | Some pre =>
      let cs := filter (call_cand pre (refs_of wasm) al asks) gs in
      (length cs, length (filter (fun g => existsb (Z.eqb g) (exports_once wasm)) cs))
  | None => (0%nat, 0%nat)
  end.

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

Theorem call_run_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall n0 ng d fuel k g,
  call_run_b wasm al K hp Sm asks n0 ng d fuel k g = true ->
  exists gl segs pg n tr1 o1 s1 r rest tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    (* the allocator, run from the module's start for `n0` bytes, answers `r` *)
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
            (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr1, o1)
    /\ end_state o1 = Some s1 /\ cstk s1 = r :: rest
    (* the caller, entered with `r` in each of its `n` parameters, ends in a state -- through its callees *)
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S (S d)) fuel [] g
            (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    (* a state of the chain from the module's start, the heap's invariant in it *)
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm n0 ng d fuel k g H.
  unfold call_run_b, own_run_pre in H.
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
  set (ics := refs_of wasm) in *.
  set (ro := reads_upto (module_trees wasm) k) in *.
  destruct (call_run_n (module_trees wasm, ta, gl, segs, pg, glos, ro) ics al K Sm asks n0 d fuel g) as [res|] eqn:Hn;
    [| discriminate H].
  clear H. unfold call_run_n in Hn.
  scrut_of_head Hn as [tg|] eqn:Tg.
  scrut_of_head Hn as [a|] eqn:Fa.
  destruct (List.find_some _ _ Fa) as [Hin Hf]. apply Z.eqb_eq in Hf.
  destruct a as [[g' n] want]. cbn [fst snd] in Hf, Hn. subst g'.
  set (mem0 := lay (fun _ => 0) segs) in *.
  set (fsd := callees_of (module_trees wasm) al K Sm asks ro ics tg) in *.
  set (fs := map (fun e : Z * list (Z * nat * list src) => (fst e, names_of (snd e))) fsd) in *.
  set (argw := call_list al K Sm ics fs tg n) in *.
  set (fids := map fst fsd) in *.
  scrut_of_head Hn as [|] eqn:Hsome.
  scrut_of_head Hn as [|] eqn:Hchk.
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hal0].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hlow].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hcon].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hpars].
  apply andb_prop in Hchk. destruct Hchk as [Hchk Hfsd].
  apply andb_prop in Hchk. destruct Hchk as [Hown Hargs].
  scrut_of_head Hn as [[tr1 o1]|] eqn:Em1.
  scrut_of_head Hn as [s1|] eqn:Ee1.
  destruct (cstk s1) as [|r rest] eqn:Es1; [discriminate Hn |].
  scrut_of_head Hn as [[tr o]|] eqn:Em.
  scrut_of_head Hn as [sf|] eqn:Ee.
  scrut_of_head Hn as [|] eqn:Hok. clear Hn.
  apply andb_prop in Hok. destruct Hok as [Hok Hinner].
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
  (* the allocator's premises: at each call of it by the caller, and by a called function *)
  assert (Hroom : forall q np y n1 rest1, In (q, al, np, 1%nat) (calls tg) -> In (q, y) tr -> cstk y = n1 :: rest1 ->
            al_ok uo_real (fun _ => told pg) gl [] (cev y) (cmem y) (cglo y) n1).
  { intros q np y n1 rest1 Hq Hy Hstk. exact (allocs_ok_ok pg al gl tg tr Hok [] q np y n1 rest1 Hq Hy Hstk). }
  assert (Hroomc : forall q c np nr y tr' o' tc q1 np1 y1 n1 rest1,
            In (q, c, np, nr) (calls tg) -> In c fids -> In (q, y) tr ->
            mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [cev y] c
                 (GuardPartModExec.frame np y) = Some (tr', o') ->
            tab (module_trees wasm) c = Some tc ->
            In (q1, al, np1, 1%nat) (calls tc) -> In (q1, y1) tr' -> cstk y1 = n1 :: rest1 ->
            al_ok uo_real (fun _ => told pg) gl [cev y] (cev y1) (cmem y1) (cglo y1) n1).
  { intros q c np nr y tr' o' tc q1 np1 y1 n1 rest1 Hq Hcin Hy Ef Tc Hq1 Hy1 Hstk.
    destruct (inner_ok_ok wasm pg al gl ics fids (rlook glos) tg d fuel tr Hinner q c np nr y tr' o' tc Hq Hcin Hy Ef Tc)
      as [Hal _].
    exact (allocs_ok_ok pg al gl tc tr' Hal [cev y] q1 np1 y1 n1 rest1 Hq1 Hy1 Hstk). }
  (* the floors *)
  assert (Hfloor : forall x gi, In x ics -> GuardPartStrictGrow.floor_of wasm x gi -> u32 (rlook glos gi) <= hp).
  { intros x gi Hx Hfl. rewrite Hg0 in Hlow. exact (floors_low_ok wasm ics (rlook glos) hp Hlow x gi Hx Hfl). }
  (* THE ENTRY CONDITION: every parameter the list names holds `r`, the pointer of the list's one object; every
     constant it names is under every floor *)
  assert (Hentry : forall q j l i, In (q, j, l) argw -> In (SParam i) l ->
            okv wasm ics (rlook glos) os1
                (cloc (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) (Z.of_nat i))).
  { intros q j l i Hl Hi. unfold pars_in in Hpars. rewrite forallb_forall in Hpars.
    specialize (Hpars (q, j, l) Hl). cbn [snd] in Hpars. rewrite forallb_forall in Hpars.
    specialize (Hpars (SParam i) Hi). cbv beta iota in Hpars. apply Nat.ltb_lt in Hpars.
    left. exists (OBytes r (bytes_at (cmem s1) r (Z.to_nat (u32 n0)))). split; [left; reflexivity |].
    split; [reflexivity |]. cbn [optr cloc]. symmetry. apply floc_rep. exact Hpars. }
  assert (Hconst : forall q j l c, In (q, j, l) argw -> In (SConst c) l -> okv wasm ics (rlook glos) os1 c).
  { intros q j l c Hl Hi. unfold consts_low in Hcon. rewrite forallb_forall in Hcon.
    specialize (Hcon (q, j, l) Hl). cbn [snd] in Hcon. rewrite forallb_forall in Hcon.
    specialize (Hcon (SConst c) Hi). cbv beta iota in Hcon.
    exact (below_all_okv wasm ics (rlook glos) os1 c Hcon). }
  (* the count word: at each call of a reference routine by the caller, and by a called function *)
  assert (Hcount : forall q x y v rest1, In (q, x, 1%nat, 0%nat) (calls tg) -> In x ics -> In (q, y) tr ->
            cstk y = v :: rest1 ->
            (forall gi, GuardPartStrictGrow.floor_of wasm x gi -> GuardPartResv.rv_below (rlook glos) gi v = false) ->
            word (cmem y) (u32 v) < 4294967295).
  { intros q x y v rest1 Hq Hx Hy Hstk Hnb.
    exact (incs_okf_ok wasm ics (rlook glos) tg tr Hinc q x 1%nat 0%nat y v rest1 Hq Hx Hy Hstk Hnb). }
  assert (Hcountc : forall q c np nr y tr' o' tc q1 x1 y1 v rest1,
            In (q, c, np, nr) (calls tg) -> In c fids -> In (q, y) tr ->
            mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [cev y] c
                 (GuardPartModExec.frame np y) = Some (tr', o') ->
            tab (module_trees wasm) c = Some tc ->
            In (q1, x1, 1%nat, 0%nat) (calls tc) -> In x1 ics -> In (q1, y1) tr' -> cstk y1 = v :: rest1 ->
            (forall gi, GuardPartStrictGrow.floor_of wasm x1 gi -> GuardPartResv.rv_below (rlook glos) gi v = false) ->
            word (cmem y1) (u32 v) < 4294967295).
  { intros q c np nr y tr' o' tc q1 x1 y1 v rest1 Hq Hcin Hy Ef Tc Hq1 Hx1 Hy1 Hstk Hnb.
    destruct (inner_ok_ok wasm pg al gl ics fids (rlook glos) tg d fuel tr Hinner q c np nr y tr' o' tc Hq Hcin Hy Ef Tc)
      as [_ Hi].
    exact (incs_okf_ok wasm ics (rlook glos) tc tr' Hi q1 x1 1%nat 0%nat y1 v rest1 Hq1 Hx1 Hy1 Hstk Hnb). }
  assert (Hics : forallb (inc_shape (module_trees wasm)) ics = true).
  { apply forallb_forall. intros x Hx. unfold ics, refs_of in Hx. apply filter_In in Hx. exact (proj2 Hx). }
  (* the theorem of the caller's shape, of this execution *)
  destruct (own_call_chain wasm al K hp Sm asks Hm g n want Hin ta gl tg k ics argw fsd Ta Hgl Hsh Tg Hics Hargs
              Hfsd Hown uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp mem0 (rlook glos) [] (fun _ => False) (fun _ => []) W0
              d fuel [] (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) tr o sf os1
              Hc1 Em (end_outst o sf Ee) Hroom Hroomc Hfloor Hentry Hconst Hcount Hcountc) as (os2 & Hc2 & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo_real bo_real [] (fun _ => told pg) (fun _ _ => 0) clz_real
              hp mem0 (rlook glos) [] (cmem sf) (cglo sf) os2 Hc2
              (fun _ => False) (fun _ => []) W0) as (L' & F' & W').
  exists gl, segs, pg, n, tr1, o1, s1, r, rest, tr, o, sf, os2, L', F'.
  split; [exact Hg |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Em1 |].
  split; [exact Ee1 |]. split; [exact Es1 |]. split; [exact Em |]. split; [exact Ee |].
  split; [exact Hc2 | exact W'].
Qed.

(* Of every function of the list `call_runs` computes of a list `gs`. *)
Theorem call_runs_closed : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall n0 ng d fuel k gs GS,
  call_runs wasm al K hp Sm asks n0 ng d fuel k gs = GS ->
  forall g cw, In (g, cw) GS ->
  exists gl segs pg n tr1 o1 s1 r rest tr o sf os2 L F,
    module_global wasm gl = Some hp /\ module_segs wasm = Some segs /\ start_pages wasm = Some pg
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel [0%nat] al
            (mkC (floc 1 [n0]) [] (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) 0%nat) = Some (tr1, o1)
    /\ end_state o1 = Some s1 /\ cstk s1 = r :: rest
    /\ mfun uo_real bo_real (tab (module_trees wasm)) [] (fun _ => told pg) (fun _ _ => 0) (S (S d)) fuel [] g
            (mkC (floc n (repeat r n)) [] (cmem s1) (cglo s1) 0%nat) = Some (tr, o)
    /\ end_state o = Some sf
    /\ calls_from uo_real bo_real wasm [] (fun _ => told pg) (fun _ _ => 0) al gl hp
                  (lay (fun _ => 0) segs) (rlook (glos_of wasm ng)) [] (cmem sf) (cglo sf) os2
    /\ world hp L F (cmem sf) (u32 (cglo sf gl)) os2.
Proof.
  intros wasm al K hp Sm asks Hm n0 ng d fuel k gs GS E g cw Hg. subst GS.
  apply (call_run_closed wasm al K hp Sm asks Hm n0 ng d fuel k g).
  unfold call_runs in Hg. unfold call_run_b.
  destruct (own_run_pre wasm al hp ng k) as [pre|]; [| destruct Hg].
  apply in_flat_map in Hg. destruct Hg as (g0 & _ & Hg).
  destruct (call_cand pre (refs_of wasm) al asks g0); [| destruct Hg].
  destruct (call_run_n pre (refs_of wasm) al K Sm asks n0 d fuel g0) as [cw0|] eqn:E0; [| destruct Hg].
  destruct Hg as [Hg | []]. injection Hg as Eg _. subst g0. rewrite E0. reflexivity.
Qed.

Print Assumptions floor_g_of.
Print Assumptions call_run_closed.
Print Assumptions call_runs_closed.
