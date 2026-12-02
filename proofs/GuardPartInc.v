(* Almide trust spine — a reference TAKEN: the routine that adds one to a
   block's count, read off a module, and what it does on a heap in the
   invariant.

   GuardPartHeapDrop.v follows the routine that takes one from a block's
   count. Code that keeps a second reference to a block calls its mirror: a
   function of thirteen instructions that returns at once for a block below
   the floor (static data) and else writes the count word one more. It calls
   nothing, and its reference run has no trap (the reference run's memory is
   every address: an engine traps where the address lies past its memory).

     inc_tree g        the tree, as the kernel reads it from a module: the
                       number of the floor's global.
     inc_runs_end      every run of it with fuel enough ends in a state: the
                       memory as it was (the block below the floor) or the
                       count word written one more (`inc_end`); the globals
                       as they were.
     inc_shape MT ic   the kernel's check of a module's function: the global
                       is read off its tree, and the tree is `inc_tree` of it
                       up to the bytes its instructions start at.
     module_inc_runs   of a module's function `inc_shape` answers `true`
                       for, FROM ANY STATE OF THE REFERENCE RUN: with fuel enough the module's own
                       execution ends in a state, the globals as they were
                       and the memory `inc_end`.
     inc_heap          `inc_end` on a heap in GuardPartHeap.v's invariant
                       whose counts are at least one, of a live block whose
                       count is not the largest a word holds: the heap in the
                       invariant with the same blocks live, their counts at
                       least one, no byte written but the block's count word,
                       and that word one more (or as it was, below the floor).
     module_inc_heap   the two together.
     ex_inc_shape      the kernel reads a module whose one function is those
                       thirteen instructions' bytes, and `inc_shape` answers
                       `true`; with `i32.sub` in the place of `i32.add`
                       (`ex_inc_shape_not`) it answers `false`.

   NOT SAID: that the count is the block's count of references, or that the
   caller keeps the reference it took; a block whose count word is
   4294967295 (the routine writes 0 there: the premise rules it out); that
   the floor this routine tests is the floor the releasing routine tests
   (each is the first global its own tree reads). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns
  GuardPartGrowRuns GuardPartAsks GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull GuardPartStrictGrow GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapGrow GuardPartHeapDrop.
Import ListNotations.
Open Scope Z_scope.

(* `local.get 0 ; global.get g ; i32.lt_u ; if ; return ; end ; local.get 0 ;
   local.get 0 ; i32.load 0 ; i32.const 1 ; i32.add ; i32.store 0 ; end`. *)
Definition inc_tree (g : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QGGet g); NPlain 4 (QBin 73); NIf 5 false false [NReturn 7] [];
   NPlain 9 (QGet 0); NPlain 11 (QGet 0); NPlain 13 (QLoad 40 0); NPlain 16 (QConst 1); NPlain 18 (QBin 106);
   NPlain 19 (QStore 54 0)].

Lemma inc_calls : forall g, calls (inc_tree g) = [].
Proof. reflexivity. Qed.

(* The count word written: one more. *)
Definition inc_mem (m : Z -> Z) (l : Z) : Z -> Z := mstore m 4 (u32 l + 0) (add32 (word m (u32 l + 0)) 1).

(* The memory the routine ends in. *)
Definition inc_end (glo : Z -> Z) (g : Z) (mem : Z -> Z) (l : Z) : Z -> Z :=
  if rv_below glo g l then mem else inc_mem mem l.

Section Inc.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Ltac ic_norm :=
  cbv beta iota zeta delta [evals eval1 inc_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word].

Ltac ic_nf c :=
  eval cbv beta iota zeta delta [evals eval1 inc_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word
    rv_below] in c.

Ltac ic_pick c E :=
  let c' := ic_nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:E
  end;
  [change (is0 1) with false | change (is0 0) with true]; ic_norm.

Theorem inc_runs_end : forall O g loc stk mem glo ev,
  forall f, (wts (inc_tree g) < f)%nat ->
  exists tr o s',
    run uo bo O f (inc_tree g) (mkC loc stk mem glo ev) = (tr, o) /\ outst o s'
    /\ cmem s' = inc_end glo g mem (loc 0) /\ cglo s' = glo.
Proof.
  intros O g loc stk mem glo ev f Hf.
  rewrite (evals_run uo bo O f (inc_tree g) _ (eq_refl : loopfree (inc_tree g) = true) Hf).
  ic_norm.
  ic_pick (rv_below glo g (loc 0)) E1.
  - assert (X1 : rv_below glo g (loc 0) = true) by exact E1.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    unfold inc_end. rewrite X1. split; reflexivity.
  - assert (X1 : rv_below glo g (loc 0) = false) by exact E1.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    unfold inc_end. rewrite X1. split; [| reflexivity].
    cbv beta delta [inc_mem add32 word]. reflexivity.
Qed.

Variable trees : Z -> option (list node).
Variable Env : list nat -> orc.

Variable ic g : Z.
Variable rho : nat -> nat.
Hypothesis Hic : trees ic = Some (repos rho (inc_tree g)).
Hypothesis Hid : forall p q, In p (poss (inc_tree g)) -> In q (poss (inc_tree g)) -> rho p = rho q -> p = q.

(* The module's own execution of it: its body's run, and no call. *)
Theorem inc_exec_s : forall d path loc mem glo ev,
  exists Oi fuel tr o sf,
    exec_s uo bo trees Env (S d) path ic Oi fuel (mkC loc [] mem glo ev) tr o /\ outst o sf
    /\ cmem sf = inc_end glo g mem (loc 0) /\ cglo sf = glo.
Proof using Hic Hid.
  intros d path loc mem glo ev.
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  destruct (inc_runs_end O0 g loc [] mem glo ev (S (wts (inc_tree g))) ltac:(lia))
    as (tr0 & o & s' & Hrun & Out & Em & Eg).
  exists O0, (S (wts (inc_tree g))), (map (rl rho) tr0), o, s'.
  split; [| split; [exact Out | split; [exact Em | exact Eg]]].
  apply (exec_s_back uo bo trees Env rho (inc_tree g) d path ic O0 _ _ tr0 o Hic eq_refl eq_refl Hid).
  - intros q x np nr Hin. rewrite inc_calls in Hin. destruct Hin.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite inc_calls in Hin. destruct Hin.
Qed.

End Inc.

Print Assumptions inc_runs_end.
Print Assumptions inc_exec_s.

(* ══ THE KERNEL'S CHECK ════════════════════════════════════════════════ *)

(* The floor's global, read off a tree. *)
Definition inc_floor (t : list node) : option Z :=
  match nth_error t 1 with
  | Some (NPlain _ (QGGet g)) => Some g
  | _ => None
  end.

Definition inc_shape (MT : list (Z * list node)) (ic : Z) : bool :=
  match tab MT ic with
  | Some t =>
      match inc_floor t with
      | Some g => same_upto MT (inc_tree g) ic
      | None => false
      end
  | None => false
  end.

Lemma inc_shape_inj : forall wasm ic,
  inc_shape (module_trees wasm) ic = true ->
  0 <= ic /\ exists rho g,
    tab (module_trees wasm) ic = Some (repos rho (inc_tree g))
    /\ (forall p q, In p (poss (inc_tree g)) -> In q (poss (inc_tree g)) -> rho p = rho q -> p = q).
Proof.
  intros wasm ic H. unfold inc_shape in H.
  destruct (tab (module_trees wasm) ic) as [t|] eqn:Et; [| discriminate H].
  destruct (inc_floor t) as [g|]; [| discriminate H].
  destruct (same_upto_inj wasm _ ic H) as (H0 & rho & Er & Hi). rewrite Et in Er.
  split; [exact H0 |]. exists rho, g. split; [exact Er | exact Hi].
Qed.

Print Assumptions inc_shape_inj.

(* A module of one function `(func (param i32) ...)` whose body is the
   thirteen instructions, with the opcode `op` where `i32.add` (106) stands;
   one page of memory and one global. *)
Definition ex_inc_mod (op : Z) : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 5; 1; 96; 1; 127; 0;
    3; 2; 1; 0;
    5; 4; 1; 1; 1; 1;
    6; 6; 1; 127; 0; 65; 0; 11;
    10; 26; 1; 24; 0;
    32; 0; 35; 0; 73; 4; 64; 15; 11; 32; 0; 32; 0; 40; 2; 0; 65; 1; op; 54; 2; 0; 11 ].

Example ex_inc_shape : inc_shape (module_trees (ex_inc_mod 106)) 0 = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_inc_shape_not : inc_shape (module_trees (ex_inc_mod 107)) 0 = false.
Proof. vm_compute. reflexivity. Qed.

Print Assumptions ex_inc_shape.
Print Assumptions ex_inc_shape_not.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Theorem module_inc_runs : forall wasm ic,
  inc_shape (module_trees wasm) ic = true ->
  exists gi, floor_of wasm ic gi /\
  forall uo bo tbl Env Tgt path loc mem glo ev,
    exists d tr o s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path ic (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cglo s' = glo /\ cmem s' = inc_end glo gi mem (loc 0).
Proof.
  intros wasm ic Hs.
  destruct (inc_shape_inj wasm ic Hs) as (I0 & rho & gi & Ti & Hid).
  exists gi. split; [exists (repos rho (inc_tree gi)); split; [exact Ti | reflexivity] |].
  intros uo bo tbl Env Tgt path loc mem glo ev.
  destruct (inc_exec_s uo bo (tab (module_trees wasm)) Env ic gi rho Ti Hid 0%nat path loc mem glo ev)
    as (Oi & fi & tri & oi & si & Exi & Outi & Emi & Egi).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path ic Oi fi _ tri oi si Exi Outi) as (Fu & HF).
  exists 1%nat, tri, oi, si, Fu.
  split; [exact HF |]. split; [exact (outst_ends oi si Outi) |]. split; [exact Egi | exact Emi].
Qed.

(* ── on a heap in the invariant ── *)

Lemma inc_word : forall mem l, word mem (u32 l) < 4294967295 ->
  word (inc_mem mem l) (u32 l) = word mem (u32 l) + 1.
Proof.
  intros mem l Hmax. pose proof (word_range mem (u32 l)) as R. pose proof (eq_refl : M32 = 4294967296) as EM.
  unfold inc_mem. rewrite word_stored. unfold add32. rewrite Z.add_0_r. rewrite word_u32. change (u32 1) with 1.
  rewrite (Z.mod_small (word mem (u32 l) + 1) M32) by lia. apply u32_same. lia.
Qed.

Theorem inc_heap : forall B L F cl p mem glo g l,
  heap_inv B L F mem p -> counted L mem -> L (u32 l, cl) -> word mem (u32 l) < 4294967295 ->
  heap_inv B L F (inc_end glo g mem l) p /\ counted L (inc_end glo g mem l)
  /\ (forall a, ~ (u32 l <= a < u32 l + 4) -> inc_end glo g mem l a = mem a)
  /\ word (inc_end glo g mem l) (u32 l)
     = (if rv_below glo g l then word mem (u32 l) else word mem (u32 l) + 1).
Proof.
  intros B L F cl p mem glo g l Inv Hcn Hl Hmax.
  pose proof (Hcn (u32 l, cl) Hl) as H1. cbn [fst] in H1.
  pose proof (inc_word mem l Hmax) as Ew.
  unfold inc_end. destruct (rv_below glo g l).
  - split; [exact Inv |]. split; [exact Hcn |]. split; [intros a _; reflexivity | reflexivity].
  - pose proof Inv as (HB0 & Hp1 & Hp2 & Hib & Hoff & Hlf & Hch & Hcapw).
    destruct (Hib (u32 l, cl) (or_introl Hl)) as (Cl & Bl & El). pose proof (bsz_range cl Cl) as Sl.
    split.
    { apply (heap_inside B L F mem _ p (u32 l, cl) Inv Hl).
      intros x X1 X2. cbn [fst snd] in X1. unfold inc_mem. apply stored_out. lia. }
    split.
    { intros b Hb.
      destruct (Hoff b (u32 l, cl) (or_introl Hb) (or_introl Hl)) as [E | O].
      - subst b. cbn [fst]. rewrite Ew. lia.
      - destruct (Hib b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
        unfold off, bend in O. cbn [fst snd] in O.
        unfold inc_mem. rewrite word_keep by lia. exact (Hcn b Hb). }
    split; [intros a Ha; unfold inc_mem; apply stored_out; lia | exact Ew].
Qed.

Theorem module_inc_heap : forall wasm ic,
  inc_shape (module_trees wasm) ic = true ->
  exists gi, floor_of wasm ic gi /\
  forall uo bo tbl Env Tgt B L F cl p path loc mem glo ev,
    heap_inv B L F mem p -> counted L mem -> L (u32 (loc 0), cl) -> word mem (u32 (loc 0)) < 4294967295 ->
    exists d tr o s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path ic (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cglo s' = glo
      /\ heap_inv B L F (cmem s') p /\ counted L (cmem s')
      /\ (forall a, ~ (u32 (loc 0) <= a < u32 (loc 0) + 4) -> cmem s' a = mem a)
      /\ word (cmem s') (u32 (loc 0))
         = (if rv_below glo gi (loc 0) then word mem (u32 (loc 0)) else word mem (u32 (loc 0)) + 1).
Proof.
  intros wasm ic Hs.
  destruct (module_inc_runs wasm ic Hs) as (gi & Fl & Runs).
  exists gi. split; [exact Fl |].
  intros uo bo tbl Env Tgt B L F cl p path loc mem glo ev Inv Hcn Hl Hmax.
  destruct (Runs uo bo tbl Env Tgt path loc mem glo ev) as (d & tr & o & s' & Fu & HF & Hend & Eg & Em).
  destruct (inc_heap B L F cl p mem glo gi (loc 0) Inv Hcn Hl Hmax) as (Inv' & Hcn' & Hfr & Hw).
  exists d, tr, o, s', Fu.
  split; [exact HF |]. split; [exact Hend |]. split; [exact Eg |]. rewrite Em.
  split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact Hfr | exact Hw].
Qed.

Print Assumptions module_inc_runs.
Print Assumptions inc_word.
Print Assumptions inc_heap.
Print Assumptions module_inc_heap.
