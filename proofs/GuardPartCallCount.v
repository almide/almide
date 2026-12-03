(* GuardPartCallCount.v -- WHAT A COMPUTED CALLER'S EXECUTION CAME TO, COUNTED.

   GuardPartCallRun.v's `call_runs` lists the functions for which the kernel
   computed an execution that meets every premise of GuardPartTrailCall.v's
   `own_call_chain`. Its three numbers per function do not tell whether the
   theorem's distinctive step ever had anything to do: a called function of
   the shape `own_ref` that holds no call of a reference routine names NO
   parameter in its entry condition, and at a call of such a function the
   derivation of the condition at the call site derives nothing.

   HERE, of a function `g` of that list, the same execution is computed again
   and five numbers are counted along its events:

     1. the events at a call by `g`'s tree of a function `callees_of` lists;
     2. of those, the calls whose called function's entry condition names one
        parameter or more (`names_of` of its list is not empty);
     3. the parameters so named, summed over those calls -- each a value the
        caller handed, read at the call (`floc`); one per operand that names
        a parameter, so a parameter two operands name counts twice;
     4. of those values, the ones under every reference routine's floor (a
        static object: the routine writes nothing); the others are, by the
        theorem's conclusion, pointers of live objects of the caller's list;
     5. the events at a call of a reference routine INSIDE the called
        functions' own executions, each run again from the state the caller
        stood in at the call.

   NUMBERS. Nothing is proved of them and no theorem reads them: they say of
   a computed instance whether an entry condition with content was met.

   NOT SAID. Everything GuardPartCallRun.v does not say. That the execution
   counted is the one `call_run_n` computed is by construction (the same two
   `mfun` expressions), not by a lemma. *)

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
  GuardPartRefRun GuardPartCallRun.
Import ListNotations.
Open Scope Z_scope.

(* Of one event `qy` of the caller's execution and one call `c` of its tree at
   that event's place, when the called function is of the list `fsd`: the
   number of parameters its entry condition names, how many of the values
   handed there lie under every floor, and the calls of a reference routine
   its own execution -- run again from the caller's state -- came to. *)
Definition call_count1 (MT : list (Z * list node)) (pg : Z) (ics : list Z) (glo : Z -> Z)
  (fsd : list (Z * list (Z * nat * list src))) (d fuel : nat) (qy : nat * cst) (c : nat * Z * nat * nat)
  : list (nat * nat * nat) :=
  if Nat.eqb (fst (fst (fst c))) (fst qy)
  then match List.find (fun e : Z * list (Z * nat * list src) => fst e =? snd (fst (fst c))) fsd with
       | Some e =>
           let vals := map (fun i : nat => floc (snd (fst c)) (cstk (snd qy)) (Z.of_nat i)) (names_of (snd e)) in
           [(length vals,
             length (filter (below_all MT ics glo) vals),
             match mfun uo_real bo_real (tab MT) [] (fun _ => told pg) (fun _ _ => 0) (S d) fuel
                        [cev (snd qy)] (snd (fst (fst c))) (GuardPartModExec.frame (snd (fst c)) (snd qy)),
                   tab MT (snd (fst (fst c))) with
             | Some (tr', _), Some tc => incs_met ics tc tr'
             | _, _ => 0%nat
             end)]
       | None => []
       end
  else [].

(* The five numbers of `g`, of the execution GuardPartCallRun.v's `call_run_n`
   computes for it (the same two `mfun` expressions). `None` when that
   execution does not end. *)
Definition call_counts (pre : list (Z * list node) * list node * Z * list (Z * list Z) * Z * list (Z * Z) * list Z)
  (ics : list Z) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) (n0 : Z) (d fuel : nat) (g : Z)
  : option (nat * nat * nat * nat * nat) :=
  match pre with
  | (MT, ta, gl, segs, pg, glos, ro) =>
      match tab MT g, List.find (fun a : ask => fst (fst a) =? g) asks with
      | Some tg, Some a =>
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
                      | Some (tr, _) =>
                          let per := flat_map (fun qy : nat * cst =>
                                                 flat_map (call_count1 MT pg ics (rlook glos)
                                                             (callees_of MT al K Sm asks ro ics tg) d fuel qy)
                                                          (calls tg)) tr in
                          Some (length per,
                                length (filter (fun x : nat * nat * nat => negb (Nat.eqb (fst (fst x)) 0%nat)) per),
                                fold_right (fun (x : nat * nat * nat) (n : nat) => (fst (fst x) + n)%nat) 0%nat per,
                                fold_right (fun (x : nat * nat * nat) (n : nat) => (snd (fst x) + n)%nat) 0%nat per,
                                fold_right (fun (x : nat * nat * nat) (n : nat) => (snd x + n)%nat) 0%nat per)
                      | None => None
                      end
                  | [] => None
                  end
              | None => None
              end
          | None => None
          end
      | _, _ => None
      end
  end.

(* The functions of `gs`, each with its five numbers. *)
Definition call_counts_of (wasm : list Z) (al : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) (n0 : Z)
  (ng d fuel k : nat) (gs : list Z) : list (Z * (nat * nat * nat * nat * nat)) :=
  match own_run_pre wasm al hp ng k with
  | Some pre =>
      flat_map (fun g => match call_counts pre (refs_of wasm) al K Sm asks n0 d fuel g with
                         | Some cw => [(g, cw)]
                         | None => []
                         end) gs
  | None => []
  end.
