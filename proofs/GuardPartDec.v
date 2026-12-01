(* Almide trust spine — the routine that takes one from a block's count and
   gives the block up when none is left, its BODY on the reference run, and
   a call of it followed.

   The routines that grow a list (GuardPartPush8.v, GuardPartResv.v) do not
   call the free routine on the old list: they call THIS routine, which
   returns at once for a block below the floor (static data), traps when the
   count is already 0, writes the count less one, and calls the free routine
   only when that is 0.

     dec_tree g ex fr   the tree, as the kernel reads it from a module: the
                        number of the floor's global, the function its trap
                        calls, the free routine it calls.
     dec_ends           every run of it that ends in a state, from ANY stack:
                        memory as it was (the block below the floor); or the
                        count word written and no call of the free routine;
                        or the count word written, the free routine called
                        once on the block in that memory, and the memory the
                        call left.
     dec_frame          in an execution that follows its call, the function
                        called there the free routine's tree, `i32.clz` the
                        count of leading zeros, the block's capacity word at
                        most 65520: NO BYTE differs at the end from the
                        memory entered but the block's count word, its first
                        payload word and the list heads at 48..99.
     call_dec           the same of a call of it, from the caller's line of
                        `exec_r` (as GuardPartHeapCalls.v's `call_free`).
     dec_shape MT dc    the kernel's check of a module's function: the three
                        are read off its tree, the tree is `dec_tree` of them
                        up to the bytes its instructions start at, and the
                        function it calls last has the free routine's tree.

   NOT SAID: that the count is the block's count of references, or what the
   routine does to it beyond the frame (the word written is in `dec_ends`);
   that it does not trap; that a block given up is not used again. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame GuardPartHeapCalls.
Import ListNotations.
Open Scope Z_scope.

Definition dec_tree (g ex fr : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QGGet g); NPlain 4 (QBin 73); NIf 5 false false [NReturn 7] [];
   NPlain 9 (QGet 0); NPlain 11 (QLoad 40 0); NPlain 14 (QConst 1); NPlain 16 (QBin 107); NPlain 17 (QSet 1);
   NPlain 19 (QGet 1); NPlain 21 (QConst 4294967295); NPlain 23 (QBin 70);
   NIf 24 false false [NPlain 26 (QConst 1); NCall 28 ex 1 0; NUnreachable 30] [];
   NPlain 32 (QGet 0); NPlain 34 (QGet 1); NPlain 36 (QStore 54 0); NPlain 39 (QGet 1); NPlain 41 (QUn 69);
   NIf 42 false false [NPlain 44 (QGet 0); NCall 46 fr 1 0] []].

Lemma dec_calls : forall g ex fr,
  calls (dec_tree g ex fr) = [(28%nat, ex, 1%nat, 0%nat); (46%nat, fr, 1%nat, 0%nat)].
Proof. reflexivity. Qed.

(* The count word written: one less. *)
Definition dec_mem (m : Z -> Z) (l : Z) : Z -> Z := mstore m 4 (u32 l + 0) (sub32 (word m (u32 l + 0)) 1).

Section Dec.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Definition dec_post (O : orc) (l : Z) (mem : Z -> Z) (ev : nat) (tr : trace) (s' : cst) : Prop :=
  cmem s' = mem
  \/ (cmem s' = dec_mem mem l /\ calls_at tr 46 = [])
  \/ (map cstk (calls_at tr 46) = [[l]] /\ map cmem (calls_at tr 46) = [dec_mem mem l]
      /\ map cev (calls_at tr 46) = [ev] /\ cmem s' = omem O ev).

Ltac dc_norm :=
  cbv beta iota zeta delta [evals eval1 dec_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    dec_post dec_mem add32 sub32 mul32 shl32 word].

Ltac dc_split :=
  match goal with
  | |- context [is0 (if ?c then 1 else 0)] =>
      destruct c eqn:?; [change (is0 1) with false | change (is0 0) with true]; dc_norm
  end.

Theorem dec_ends : forall O g ex fr f s tr o,
  run uo bo O f (dec_tree g ex fr) s = (tr, o) ->
  forall s', outst o s' -> dec_post O (cloc s 0) (cmem s) (cev s) tr s'.
Proof.
  intros O g ex fr f [loc stk mem glo ev] tr o E s' Hs'.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (run_evals uo bo O f (dec_tree g ex fr) _ tr o
                (eq_refl : loopfree (dec_tree g ex fr) = true) E Ho) as Ev.
  clear E Ho. cbn [cloc cmem cev]. revert Ev. dc_norm.
  dc_split.
  - (* below the floor *)
    intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- <-]. cbn [outst] in Hs'. subst s'.
    dc_norm. left. reflexivity.
  - dc_split.
    + (* the count was 0: the trap *)
      intros Ev. apply pair_equal_spec in Ev. destruct Ev as [_ <-]. destruct Hs'.
    + dc_split.
      * (* none left: the free routine *)
        intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- <-]. cbn [outst] in Hs'. subst s'.
        dc_norm. right. right. repeat split.
      * intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- <-]. cbn [outst] in Hs'. subst s'.
        dc_norm. right. left. split; reflexivity.
Qed.

Variable trees : Z -> option (list node).
Variable tbl : list Z.

Theorem dec_frame : forall rho fm g ex fr d Or fuel s tr o,
  trees fm = Some (repos rho (dec_tree g ex fr)) -> trees fr = Some free_tree -> 0 <= fr -> clz_means uo ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o ->
  word (cmem s) (u32 (cloc s 0) + 8) <= 65520 ->
  forall s', outst o s' ->
  forall z, ~ (u32 (cloc s 0) <= z < u32 (cloc s 0) + 4) -> ~ (u32 (cloc s 0) + 12 <= z < u32 (cloc s 0) + 16) ->
    ~ (48 <= z < 100) -> cmem s' z = cmem s z.
Proof.
  intros rho fm g ex fr d Or fuel s tr1 o Hm Hfr Hfr0 Hclz He Hcap s' Hs' z H1 H2 H3.
  destruct (exec_r_repos uo bo trees tbl rho (dec_tree g ex fr) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  destruct (dec_ends Or g ex fr fuel s tr o Hrun s' Hs') as [E | [[E _] | (S4 & M4 & E4 & E)]].
  - rewrite E. reflexivity.
  - rewrite E. unfold dec_mem. apply stored_out. lia.
  - destruct (calls_at_one3 tr 46 _ _ _ S4 M4 E4) as (y & Iy & Ys & Ym & Ye).
    pose proof (call_free uo bo trees tbl d Or fr y (cloc s 0) [] Hfr Hfr0 Hclz Ys
                  ltac:(rewrite Ym; rewrite (word_ext _ (cmem s) (u32 (cloc s 0) + 8));
                        [exact Hcap | intros x Hx; unfold dec_mem; apply stored_out; lia])
                  (Hcalls 46%nat fr 1%nat 0%nat y ltac:(rewrite dec_calls; cbn [In]; tauto) Iy)) as HF.
    rewrite Ye, Ym in HF. rewrite E. rewrite (HF z H2 H3). unfold dec_mem. apply stored_out. lia.
Qed.

(* A call of it, from the caller's line. *)
Lemma call_dec : forall d Or dc rho g ex fr y t rest,
  trees dc = Some (repos rho (dec_tree g ex fr)) -> 0 <= dc ->
  trees fr = Some free_tree -> 0 <= fr -> clz_means uo ->
  cstk y = t :: rest -> word (cmem y) (u32 t + 8) <= 65520 ->
  call_line uo bo trees tbl (S d) Or dc 1 0 y ->
  forall z, ~ (u32 t <= z < u32 t + 4) -> ~ (u32 t + 12 <= z < u32 t + 16) -> ~ (48 <= z < 100) ->
    omem Or (cev y) z = cmem y z.
Proof.
  intros d Or dc rho g ex fr y t rest Hdc Hdc0 Hfr Hfr0 Hclz Hy Hcap [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & _ & El) & Hsf & (Bm & _ & _)).
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Hy in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    intros z H1 H2 H3. rewrite Bm.
    rewrite (dec_frame rho dc g ex fr d O' fuel' s0 tr0 o0 Hdc Hfr Hfr0 Hclz He0
               ltac:(rewrite L0, Em; exact Hcap) sf Hsf z
               ltac:(rewrite L0; exact H1) ltac:(rewrite L0; exact H2) H3).
    rewrite Em. reflexivity.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hdc in Hn. discriminate Hn.
Qed.

End Dec.

Print Assumptions dec_ends.
Print Assumptions dec_frame.
Print Assumptions call_dec.

(* ══ THE KERNEL'S CHECK ════════════════════════════════════════════════ *)

(* The floor's global, the function the trap calls and the function called
   last, read off a tree. *)
Definition dec_parts (t : list node) : option (Z * Z * Z) :=
  match nth_error t 1, nth_error t 12, nth_error t 18 with
  | Some (NPlain _ (QGGet g)), Some (NIf _ _ _ (_ :: NCall _ ex _ _ :: _) _),
    Some (NIf _ _ _ (_ :: NCall _ fr _ _ :: _) _) => Some (g, ex, fr)
  | _, _, _ => None
  end.

Definition dec_shape (MT : list (Z * list node)) (dc : Z) : bool :=
  match tab MT dc with
  | Some t =>
      match dec_parts t with
      | Some (g, ex, fr) =>
          same_upto MT (dec_tree g ex fr) dc
          && ((0 <=? fr) && match tab MT fr with Some t' => tree_eqb t' free_tree | None => false end)
      | None => false
      end
  | None => false
  end.

Theorem dec_shape_at : forall wasm dc,
  dec_shape (module_trees wasm) dc = true ->
  0 <= dc /\ exists rho g ex fr,
    tab (module_trees wasm) dc = Some (repos rho (dec_tree g ex fr))
    /\ 0 <= fr /\ tab (module_trees wasm) fr = Some free_tree.
Proof.
  intros wasm dc H. unfold dec_shape in H.
  destruct (tab (module_trees wasm) dc) as [t|] eqn:Et; [| discriminate H].
  destruct (dec_parts t) as [[[g ex] fr]|]; [| discriminate H].
  apply andb_true_iff in H. destruct H as [H1 H2].
  destruct (same_upto_at wasm _ dc H1) as (H0 & rho & Er). rewrite Et in Er.
  destruct (tab_at wasm fr free_tree H2) as [F0 Tf].
  split; [exact H0 |]. exists rho, g, ex, fr. split; [exact Er |]. split; [exact F0 | exact Tf].
Qed.

Print Assumptions dec_shape_at.
