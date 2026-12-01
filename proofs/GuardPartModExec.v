(* Almide trust spine — a module's own execution, and that it is one of the
   executions the theorems are about.

   GuardCalleeExec.v's `exec_r` (an execution that FOLLOWS its calls) is a
   run of one function's tree with a table of answers, each answer tied to
   an execution of the function called. It says so itself: it is that
   file's own account of a call, not a semantics of the module.

   Here a call RUNS the function called:

     mnode, mrun   the reference run (GuardWasmRef.v's `node_run`, `run`)
                   with a call answered by a handler: what the handler
                   returns for the instruction and the state it was come to
                   -- memory, globals, results -- or nothing (the call does
                   not come back: a trap). `memory.size` and `memory.grow`
                   are answered by an environment `E`, as the reference run
                   leaves them.
     frame np y    the state a function is entered in from a call come to
                   in `y`: the call's `np` operands in its first locals,
                   EVERY OTHER LOCAL 0, an EMPTY stack, the memory and the
                   globals of `y`.
     mfun d fuel path f s0
                   function `f` from `s0`, calls nested at most `d` deep:
                   `mrun` of its tree, where a call of a function of the
                   module is `mfun` of that function from `frame` (one less
                   deep), handing back the memory and globals it ended with
                   and the top of its stack -- nothing when it does not end
                   in a state or leaves fewer values than the call takes
                   back; a call of a function with no tree (an import, or
                   a body the kernel reads no tree of) is answered by the
                   environment, the globals kept; a call
                   through the table goes to the function the environment
                   names, when the table holds it.

     sim           a run of `mrun` that ends in a state IS a reference run
                   under a table of answers that answers every call it came
                   to as the handler did.
     mfun_exec     so: when `mfun` ends in a state, that execution is an
                   `exec_r`. Every theorem of the form "every execution
                   that follows its calls and ends, ends so" is a theorem
                   of the module's own execution.

   NOT SAID: the converse -- that an `exec_r` is the module's execution
   (`exec_r` lets a function be entered with any other locals and any
   stack; for the executions that enter every function from its frame the
   converse is GuardPartModBack.v's). A function whose body is not read has
   no tree, and a call of it is answered as an import's is: the globals
   kept, whatever the body does (GuardPartOnce.v's `a_bodies` counts the
   bodies with no tree). A callee out of fuel or of depth is `None`, as a
   trap is. A load or a store past the end of memory does not stop the run.
   The environment answers what the reference run leaves open: the model
   has no size of memory and no table of indices. A function's own locals
   are zero whatever their types; a call leaving two values or more hands
   back the callee's stack from its top. The reference run is this
   development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec.
Import ListNotations.
Open Scope Z_scope.

(* An answer: memory, the globals, the results. *)
Definition ans : Type := ((Z -> Z) * (Z -> Z) * (nat -> Z))%type.

Definition const_orc (a : ans) : orc := mkO (fun _ => fst (fst a)) (fun _ => snd (fst a)) (fun _ => snd a).

Definition agree_at (O O' : orc) (k : nat) : Prop :=
  omem O k = omem O' k /\ oglo O k = oglo O' k /\ oval O k = oval O' k.

Definition answers_at (O : orc) (k : nat) (a : ans) : Prop :=
  omem O k = fst (fst a) /\ oglo O k = snd (fst a) /\ oval O k = snd a.

Definition upd (O : orc) (k : nat) (a : ans) : orc :=
  mkO (fun j => if (j =? k)%nat then fst (fst a) else omem O j)
      (fun j => if (j =? k)%nat then snd (fst a) else oglo O j)
      (fun j => if (j =? k)%nat then snd a else oval O j).

Lemma agree_refl : forall O k, agree_at O O k.
Proof. intros O k. repeat split. Qed.

Lemma agree_trans : forall O1 O2 O3 k, agree_at O1 O2 k -> agree_at O2 O3 k -> agree_at O1 O3 k.
Proof.
  intros O1 O2 O3 k (A1 & A2 & A3) (B1 & B2 & B3).
  split; [rewrite A1; exact B1 |]. split; [rewrite A2; exact B2 | rewrite A3; exact B3].
Qed.

Lemma agree_answers : forall O O' k a, agree_at O' O k -> answers_at O k a -> answers_at O' k a.
Proof.
  intros O O' k a (A1 & A2 & A3) (B1 & B2 & B3).
  split; [rewrite A1; exact B1 |]. split; [rewrite A2; exact B2 | rewrite A3; exact B3].
Qed.

Lemma upd_answers : forall O k a, answers_at (upd O k a) k a.
Proof. intros O k a. unfold answers_at, upd. cbn [omem oglo oval]. rewrite Nat.eqb_refl. repeat split. Qed.

Lemma upd_below : forall O k a j, (j < k)%nat -> agree_at (upd O k a) O j.
Proof.
  intros O k a j Hj. unfold agree_at, upd. cbn [omem oglo oval].
  replace (j =? k)%nat with false by (symmetry; apply Nat.eqb_neq; lia). repeat split.
Qed.

(* A call's place is an instruction's. *)
Lemma calls_poss_all : forall b,
  Forall (fun n => forall q x np nr, In (q, x, np, nr) (calls1 n) -> In q (poss1 n)) b ->
  forall q x np nr, In (q, x, np, nr) (flat_map calls1 b) -> In q (flat_map poss1 b).
Proof.
  induction b as [|n r IH]; intros Hall q x np nr Hin; [destruct Hin |].
  cbn [flat_map] in *. inversion Hall as [| n' r' Hn Hr]; subst.
  apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
  - left. exact (Hn q x np nr Hin).
  - right. exact (IH Hr q x np nr Hin).
Qed.

Lemma calls1_poss : forall n q x np nr, In (q, x, np, nr) (calls1 n) -> In q (poss1 n).
Proof.
  apply (each_node (fun n => forall q x np nr, In (q, x, np, nr) (calls1 n) -> In q (poss1 n))).
  - intros p res body Hb q x np nr Hin. cbn [calls1 poss1] in *. right. exact (calls_poss_all body Hb q x np nr Hin).
  - intros p res body Hb q x np nr Hin. cbn [calls1 poss1] in *. right. exact (calls_poss_all body Hb q x np nr Hin).
  - intros p res he thn els Ht He q x np nr Hin. cbn [calls1 poss1] in *. right.
    apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
    + left. exact (calls_poss_all thn Ht q x np nr Hin).
    + right. exact (calls_poss_all els He q x np nr Hin).
  - intros n. destruct n; try exact I; intros q x0 np0 nr0 Hin; cbn [calls1] in Hin; try (destruct Hin; fail).
    destruct Hin as [E | []]. injection E as <- _ _ _. cbn [poss1 npos]. left. reflexivity.
Qed.

Lemma calls_poss : forall ns q x np nr, In (q, x, np, nr) (calls ns) -> In q (poss ns).
Proof.
  intros ns. apply calls_poss_all. apply Forall_forall. intros n _. exact (calls1_poss n).
Qed.

Section Sim.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* What the reference run leaves open; how a call is answered. *)
Variable E : orc.
Variable H : node -> cst -> option ans.

Definition mnode (rec : list node -> cst -> trace * outcome) (n : node) (s : cst) : trace * outcome :=
  match n with
  | NCall pos _ _ _ =>
      match H n s with
      | Some a => node_run uo bo (const_orc a) rec n s
      | None => ([(pos, s)], OTrap)
      end
  | _ => node_run uo bo E rec n s
  end.

Fixpoint mrun (fuel : nat) (ns : list node) (s : cst) : trace * outcome :=
  match fuel with
  | 0%nat => ([], OFuel)
  | S f =>
      match ns with
      | [] => ([], ONext s)
      | n :: r =>
          let '(t1, o1) := mnode (mrun f) n s in
          match o1 with
          | ONext s' => let '(t2, o2) := mrun f r s' in (t1 ++ t2, o2)
          | _ => (t1, o1)
          end
      end
  end.

(* An instruction that asks the table of answers asks it at one number. *)
Lemma ask_agree : forall O O' rec rec' n s,
  match n with NCall _ _ _ _ | NOther _ _ _ _ => True | _ => False end ->
  agree_at O O' (cev s) -> node_run uo bo O rec n s = node_run uo bo O' rec' n s.
Proof.
  intros O O' rec rec' n s Hn (A1 & A2 & A3).
  destruct n; try destruct Hn; cbn [node_run]; unfold results; rewrite ?A1, ?A2, ?A3; reflexivity.
Qed.

(* Where a run of one instruction ends, it has made no fewer calls. *)
Lemma node_ends_later : forall O f n s t o s',
  node_run uo bo O (run uo bo O f) n s = (t, o) -> outst o s' -> (cev s <= cev s')%nat.
Proof.
  intros O f n s t o s' E0 Hs'.
  destruct (node_rises_step uo bo O f (rises uo bo O f) n s t o E0) as [Hr He].
  pose proof (rising_last t _ Hr). specialize (He s' Hs'). lia.
Qed.

Definition sim_list (f : nat) : Prop :=
  forall ns s tr o sf, NoDup (poss ns) -> mrun f ns s = (tr, o) -> outst o sf ->
  forall O0, exists O,
    (forall k, (k < cev s)%nat -> agree_at O O0 k)
    /\ (forall O', (forall k, (cev s <= k < cev sf)%nat -> agree_at O' O k) -> run uo bo O' f ns s = (tr, o))
    /\ (forall q x np nr y, In (q, y) tr -> In (q, x, np, nr) (calls ns) ->
          (np <= length (cstk y))%nat
          /\ exists a, H (NCall q x np nr) y = Some a /\ answers_at O (cev y) a /\ (cev y < cev sf)%nat).

Definition sim_node (f : nat) : Prop :=
  forall n s tr o sf, NoDup (poss1 n) -> mnode (mrun f) n s = (tr, o) -> outst o sf ->
  forall O0, exists O,
    (forall k, (k < cev s)%nat -> agree_at O O0 k)
    /\ (forall O', (forall k, (cev s <= k < cev sf)%nat -> agree_at O' O k) ->
          node_run uo bo O' (run uo bo O' f) n s = (tr, o))
    /\ (forall q x np nr y, In (q, y) tr -> In (q, x, np, nr) (calls1 n) ->
          (np <= length (cstk y))%nat
          /\ exists a, H (NCall q x np nr) y = Some a /\ answers_at O (cev y) a /\ (cev y < cev sf)%nat).

(* An instruction that asks nothing and runs no list. *)
Lemma sim_leaf : forall f n s tr o sf,
  match n with
  | NPlain _ _ | NBr _ _ | NBrIf _ _ | NBrTable _ _ _ | NReturn _ | NUnreachable _ => True
  | _ => False
  end ->
  mnode (mrun f) n s = (tr, o) -> outst o sf ->
  forall O0, exists O,
    (forall k, (k < cev s)%nat -> agree_at O O0 k)
    /\ (forall O', (forall k, (cev s <= k < cev sf)%nat -> agree_at O' O k) ->
          node_run uo bo O' (run uo bo O' f) n s = (tr, o))
    /\ (forall q x np nr y, In (q, y) tr -> In (q, x, np, nr) (calls1 n) ->
          (np <= length (cstk y))%nat
          /\ exists a, H (NCall q x np nr) y = Some a /\ answers_at O (cev y) a /\ (cev y < cev sf)%nat).
Proof.
  intros f n s tr o sf Hn E0 Hsf O0. exists O0.
  split; [intros k _; apply agree_refl |]. split.
  - intros O' _. destruct n; try destruct Hn; cbn [mnode node_run] in *; exact E0.
  - intros q x np nr y _ Hc. destruct n; try destruct Hn; cbn [calls1] in Hc; destruct Hc.
Qed.

(* A list run under an instruction that leaves it by `leave`. *)
Lemma sim_wrap : forall f pos res outer body s t ob sf,
  sim_list f -> NoDup (pos :: poss body) -> mrun f body (with_stk s []) = (t, ob) ->
  outst (leave res outer ob) sf ->
  forall O0, exists O,
    (forall k, (k < cev s)%nat -> agree_at O O0 k)
    /\ (forall O', (forall k, (cev s <= k < cev sf)%nat -> agree_at O' O k) ->
          run uo bo O' f body (with_stk s []) = (t, ob))
    /\ (forall q x np nr y, In (q, y) ((pos, s) :: t) -> In (q, x, np, nr) (calls body) ->
          (np <= length (cstk y))%nat
          /\ exists a, H (NCall q x np nr) y = Some a /\ answers_at O (cev y) a /\ (cev y < cev sf)%nat).
Proof.
  intros f pos res outer body s t ob sf IH ND Eb Hsf O0.
  destruct (leave_cev res outer ob sf Hsf) as (sb & Hsb & Ecv).
  apply NoDup_cons_iff in ND. destruct ND as [Npos NDb].
  destruct (IH body (with_stk s []) t ob sb NDb Eb Hsb O0) as (O & A & L & C).
  change (cev (with_stk s [])) with (cev s) in A, L.
  exists O. split; [exact A |]. split.
  - intros O' HO'. apply L. intros k Hk. apply HO'. rewrite Ecv. exact Hk.
  - intros q x np nr y Hy Hc. destruct Hy as [Ey | Hy].
    + injection Ey as <- <-. exfalso. apply Npos. exact (calls_poss body _ _ _ _ Hc).
    + destruct (C q x np nr y Hy Hc) as (Hnp & a & Ha & Hans & Hlt).
      split; [exact Hnp |]. exists a. split; [exact Ha |]. split; [exact Hans | rewrite Ecv; exact Hlt].
Qed.

Lemma sim_node_step : forall f, sim_list f -> sim_node f.
Proof.
  intros f IH n s tr o sf ND E0 Hsf O0.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d0
                 | pos | pos | pos x np nr | pos np nr wm].
  - exact (sim_leaf f (NPlain pos i) s tr o sf I E0 Hsf O0).
  - (* a block *)
    cbn [mnode node_run] in E0.
    destruct (mrun f body (with_stk s [])) as [t ob] eqn:Eb. injection E0 as <- <-.
    cbn [poss1] in ND.
    destruct (sim_wrap f pos res (cstk s) body s t ob sf IH ND Eb Hsf O0) as (O & A & L & C).
    exists O. split; [exact A |]. split; [| exact C].
    intros O' HO'. cbn [node_run]. rewrite (L O' HO'). reflexivity.
  - (* a loop *)
    cbn [mnode node_run] in E0.
    destruct (mrun f body (with_stk s [])) as [t ob] eqn:Eb.
    cbn [poss1] in ND.
    assert (Once : (tr, o) = ((pos, s) :: t, leave res (cstk s) ob) ->
              (forall O', run uo bo O' f body (with_stk s []) = (t, ob) ->
                 node_run uo bo O' (run uo bo O' f) (NLoop pos res body) s = ((pos, s) :: t, leave res (cstk s) ob)) ->
              exists O,
                (forall k, (k < cev s)%nat -> agree_at O O0 k)
                /\ (forall O', (forall k, (cev s <= k < cev sf)%nat -> agree_at O' O k) ->
                      node_run uo bo O' (run uo bo O' f) (NLoop pos res body) s = (tr, o))
                /\ (forall q x np nr y, In (q, y) tr -> In (q, x, np, nr) (calls1 (NLoop pos res body)) ->
                      (np <= length (cstk y))%nat
                      /\ exists a, H (NCall q x np nr) y = Some a /\ answers_at O (cev y) a /\ (cev y < cev sf)%nat)).
    { intros Eq Hn. injection Eq as -> ->.
      destruct (sim_wrap f pos res (cstk s) body s t ob sf IH ND Eb Hsf O0) as (O & A & L & C).
      exists O. split; [exact A |]. split; [| exact C].
      intros O' HO'. exact (Hn O' (L O' HO')). }
    destruct ob as [sb | l sb | sb | |];
      try (apply Once; [symmetry; exact E0 | intros O' R; cbn [node_run]; rewrite R; reflexivity]).
    destruct l as [|l];
      [| apply Once; [symmetry; exact E0 | intros O' R; cbn [node_run]; rewrite R; reflexivity]].
    (* a branch to the loop: its body again *)
    destruct (mrun f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:El. injection E0 as <- <-.
    pose proof ND as ND0. apply NoDup_cons_iff in ND. destruct ND as [Npos NDb].
    destruct (IH body (with_stk s []) t (OBr 0 sb) sb NDb Eb eq_refl O0) as (O1 & A1 & L1 & C1).
    change (cev (with_stk s [])) with (cev s) in A1, L1.
    assert (NDl : NoDup (poss [NLoop pos res body])).
    { unfold poss. cbn [flat_map poss1]. rewrite app_nil_r. exact ND0. }
    destruct (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' sf NDl El Hsf O1) as (O2 & A2 & L2 & C2).
    change (cev (with_stk sb (cstk s))) with (cev sb) in A2, L2.
    pose proof (L1 O1 (fun k _ => agree_refl O1 k)) as R1.
    pose proof (L2 O2 (fun k _ => agree_refl O2 k)) as R2.
    destruct (run_calls_rise uo bo O1 f body _ t _ R1) as (_ & _ & G1 & _).
    specialize (G1 sb eq_refl). cbn [with_stk cev] in G1.
    destruct (run_calls_rise uo bo O2 f _ _ t' o' R2) as (_ & _ & G2 & _).
    specialize (G2 sf Hsf). cbn [with_stk cev] in G2.
    exists O2. split; [| split].
    + intros k Hk. apply (agree_trans O2 O1 O0 k); [apply A2; lia | apply A1; exact Hk].
    + intros O' HO'. cbn [node_run].
      rewrite (L1 O'); [| intros k Hk; apply (agree_trans O' O2 O1 k); [apply HO'; lia | apply A2; lia]].
      cbv beta iota.
      rewrite (L2 O'); [reflexivity | intros k Hk; apply HO'; lia].
    + intros q x np nr y Hy Hc. cbn [calls1] in Hc. destruct Hy as [Ey | Hy].
      * injection Ey as <- <-. exfalso. apply Npos. exact (calls_poss body _ _ _ _ Hc).
      * apply in_app_or in Hy. destruct Hy as [Hy | Hy].
        -- destruct (C1 q x np nr y Hy Hc) as (Hnp & a & Ha & Hans & Hlt).
           split; [exact Hnp |]. exists a. split; [exact Ha |]. split; [| lia].
           apply (agree_answers O1 O2 (cev y) a); [apply A2; exact Hlt | exact Hans].
        -- assert (Hc' : In (q, x, np, nr) (calls [NLoop pos res body]))
             by (unfold calls; cbn [flat_map calls1]; rewrite app_nil_r; exact Hc).
           exact (C2 q x np nr y Hy Hc').
  - (* an if *)
    cbn [mnode node_run] in E0. destruct (cstk s) as [|c st] eqn:Es.
    { injection E0 as <- <-. destruct Hsf. }
    cbn [poss1] in ND. pose proof ND as ND0. apply NoDup_cons_iff in ND. destruct ND as [Npos NDb].
    destruct (u32 c =? 0) eqn:Ec0.
    + (* the else list *)
      destruct (mrun f els (with_stk s [])) as [t ob] eqn:Eb. injection E0 as <- <-.
      assert (NDe : NoDup (pos :: poss els)).
      { constructor; [intros Hi; apply Npos; apply in_or_app; right; exact Hi | exact (NoDup_app_remove_l _ _ NDb)]. }
      destruct (sim_wrap f pos res st els s t ob sf IH NDe Eb Hsf O0) as (O & A & L & C).
      exists O. split; [exact A |]. split.
      * intros O' HO'. cbn [node_run]. rewrite Es, Ec0. rewrite (L O' HO'). reflexivity.
      * intros q x np nr y Hy Hc. cbn [calls1] in Hc. apply in_app_or in Hc. destruct Hc as [Hc | Hc].
        -- exfalso. pose proof (calls_poss thn _ _ _ _ Hc) as Pc. destruct Hy as [Ey | Hy].
           ++ injection Ey as <- <-. apply Npos. apply in_or_app. left. exact Pc.
           ++ pose proof (L O (fun k _ => agree_refl O k)) as R.
              exact (nodup_app_disj _ _ _ q NDb Pc (trace_poss uo bo O f els _ t ob R q y Hy)).
        -- exact (C q x np nr y Hy Hc).
    + (* the then list *)
      destruct (mrun f thn (with_stk s [])) as [t ob] eqn:Eb. injection E0 as <- <-.
      assert (NDt : NoDup (pos :: poss thn)).
      { constructor; [intros Hi; apply Npos; apply in_or_app; left; exact Hi | exact (NoDup_app_remove_r _ _ NDb)]. }
      destruct (sim_wrap f pos res st thn s t ob sf IH NDt Eb Hsf O0) as (O & A & L & C).
      exists O. split; [exact A |]. split.
      * intros O' HO'. cbn [node_run]. rewrite Es, Ec0. rewrite (L O' HO'). reflexivity.
      * intros q x np nr y Hy Hc. cbn [calls1] in Hc. apply in_app_or in Hc. destruct Hc as [Hc | Hc].
        -- exact (C q x np nr y Hy Hc).
        -- exfalso. pose proof (calls_poss els _ _ _ _ Hc) as Pc. destruct Hy as [Ey | Hy].
           ++ injection Ey as <- <-. apply Npos. apply in_or_app. right. exact Pc.
           ++ pose proof (L O (fun k _ => agree_refl O k)) as R.
              exact (nodup_app_disj _ _ _ q NDb (trace_poss uo bo O f thn _ t ob R q y Hy) Pc).
  - exact (sim_leaf f (NBr pos l) s tr o sf I E0 Hsf O0).
  - exact (sim_leaf f (NBrIf pos l) s tr o sf I E0 Hsf O0).
  - exact (sim_leaf f (NBrTable pos ls d0) s tr o sf I E0 Hsf O0).
  - exact (sim_leaf f (NReturn pos) s tr o sf I E0 Hsf O0).
  - exact (sim_leaf f (NUnreachable pos) s tr o sf I E0 Hsf O0).
  - (* a call: the handler's answer *)
    cbn [mnode] in E0. destruct (H (NCall pos x np nr) s) as [a|] eqn:Eh.
    2:{ injection E0 as <- <-. destruct Hsf. }
    cbn [node_run] in E0. destruct (np <=? length (cstk s))%nat eqn:Enp.
    2:{ injection E0 as <- <-. destruct Hsf. }
    injection E0 as <- <-. cbn [outst] in Hsf. subst sf. cbn [cev].
    exists (upd O0 (cev s) a). split; [intros k Hk; apply upd_below; exact Hk |]. split.
    + intros O' HO'.
      rewrite (ask_agree O' (const_orc a) (run uo bo O' f) (run uo bo O' f) (NCall pos x np nr) s I).
      * cbn [node_run]. rewrite Enp. reflexivity.
      * specialize (HO' (cev s) ltac:(lia)).
        destruct (agree_answers _ _ _ _ HO' (upd_answers O0 (cev s) a)) as (B1 & B2 & B3).
        unfold agree_at, const_orc. cbn [omem oglo oval]. split; [exact B1 |]. split; [exact B2 | exact B3].
    + intros q x' np' nr' y Hy Hc. cbn [calls1] in Hc. destruct Hc as [Ec | []]. injection Ec as <- <- <- <-.
      destruct Hy as [Ey | []]. injection Ey as <-.
      split; [apply Nat.leb_le; exact Enp |]. exists a. split; [exact Eh |]. split; [apply upd_answers | lia].
  - (* memory.size, memory.grow: the environment's answer *)
    cbn [mnode node_run] in E0. destruct (np <=? length (cstk s))%nat eqn:Enp.
    2:{ injection E0 as <- <-. destruct Hsf. }
    injection E0 as <- <-. cbn [outst] in Hsf. subst sf. cbn [cev].
    exists (upd O0 (cev s) (omem E (cev s), oglo E (cev s), oval E (cev s))). split; [intros k Hk; apply upd_below; exact Hk |]. split.
    + intros O' HO'.
      rewrite (ask_agree O' E (run uo bo O' f) (run uo bo O' f) (NOther pos np nr wm) s I).
      * cbn [node_run]. rewrite Enp. reflexivity.
      * specialize (HO' (cev s) ltac:(lia)).
        destruct (agree_answers _ _ _ _ HO' (upd_answers O0 (cev s) (omem E (cev s), oglo E (cev s), oval E (cev s))))
          as (B1 & B2 & B3).
        split; [exact B1 |]. split; [exact B2 | exact B3].
    + intros q x' np' nr' y _ Hc. cbn [calls1] in Hc. destruct Hc.
Qed.

Theorem sim : forall f, sim_list f.
Proof.
  induction f as [|f IH]; intros ns s tr o sf ND E0 Hsf O0; cbn [mrun] in E0.
  - injection E0 as <- <-. destruct Hsf.
  - destruct ns as [|n r].
    + injection E0 as <- <-. cbn [outst] in Hsf. subst sf. exists O0.
      split; [intros k _; apply agree_refl |]. split; [intros O' _; reflexivity | intros q x np nr y []].
    + unfold poss in ND. cbn [flat_map] in ND.
      pose proof (NoDup_app_remove_r _ _ ND) as NDn. pose proof (NoDup_app_remove_l _ _ ND) as NDr.
      destruct (mnode (mrun f) n s) as [t1 o1] eqn:E1.
      destruct o1 as [s1 | l s1 | s1 | |].
      1:{ (* the instruction goes on to the rest *)
        destruct (mrun f r s1) as [t2 o2] eqn:E2. injection E0 as <- <-.
        destruct (sim_node_step f IH n s t1 (ONext s1) s1 NDn E1 eq_refl O0) as (O1 & A1 & L1 & C1).
        destruct (IH r s1 t2 o2 sf NDr E2 Hsf O1) as (O2 & A2 & L2 & C2).
        pose proof (L1 O1 (fun k _ => agree_refl O1 k)) as R1.
        pose proof (L2 O2 (fun k _ => agree_refl O2 k)) as R2.
        pose proof (node_ends_later O1 f n s t1 _ s1 R1 eq_refl) as G1.
        destruct (run_calls_rise uo bo O2 f r s1 t2 o2 R2) as (_ & _ & G2 & _). specialize (G2 sf Hsf).
        exists O2. split; [| split].
        - intros k Hk. apply (agree_trans O2 O1 O0 k); [apply A2; lia | apply A1; exact Hk].
        - intros O' HO'. cbn [run].
          rewrite (L1 O'); [| intros k Hk; apply (agree_trans O' O2 O1 k); [apply HO'; lia | apply A2; lia]].
          cbv beta iota.
          rewrite (L2 O'); [reflexivity | intros k Hk; apply HO'; lia].
        - intros q x np nr y Hy Hc. unfold calls in Hc. cbn [flat_map] in Hc.
          apply in_app_or in Hy. apply in_app_or in Hc.
          destruct Hy as [Hy | Hy]; destruct Hc as [Hc | Hc].
          + destruct (C1 q x np nr y Hy Hc) as (Hnp & a & Ha & Hans & Hlt).
            split; [exact Hnp |]. exists a. split; [exact Ha |]. split; [| lia].
            apply (agree_answers O1 O2 (cev y) a); [apply A2; exact Hlt | exact Hans].
          + exfalso. exact (nodup_app_disj _ _ _ q ND (node_trace_poss uo bo O1 f n s t1 _ R1 q y Hy)
                              (calls_poss r _ _ _ _ Hc)).
          + exfalso. exact (nodup_app_disj _ _ _ q ND (calls1_poss n _ _ _ _ Hc)
                              (trace_poss uo bo O2 f r s1 t2 o2 R2 q y Hy)).
          + exact (C2 q x np nr y Hy Hc). }
      { injection E0 as <- <-.
        destruct (sim_node_step f IH n s t1 _ sf NDn E1 Hsf O0) as (O1 & A1 & L1 & C1).
        exists O1. split; [exact A1 |]. split.
        - intros O' HO'. cbn [run]. rewrite (L1 O' HO'). reflexivity.
        - intros q x np nr y Hy Hc. unfold calls in Hc. cbn [flat_map] in Hc. apply in_app_or in Hc.
          destruct Hc as [Hc | Hc]; [exact (C1 q x np nr y Hy Hc) |].
          exfalso. pose proof (L1 O1 (fun k _ => agree_refl O1 k)) as R1.
          exact (nodup_app_disj _ _ _ q ND (node_trace_poss uo bo O1 f n s t1 _ R1 q y Hy)
                   (calls_poss r _ _ _ _ Hc)). }
      { injection E0 as <- <-.
        destruct (sim_node_step f IH n s t1 _ sf NDn E1 Hsf O0) as (O1 & A1 & L1 & C1).
        exists O1. split; [exact A1 |]. split.
        - intros O' HO'. cbn [run]. rewrite (L1 O' HO'). reflexivity.
        - intros q x np nr y Hy Hc. unfold calls in Hc. cbn [flat_map] in Hc. apply in_app_or in Hc.
          destruct Hc as [Hc | Hc]; [exact (C1 q x np nr y Hy Hc) |].
          exfalso. pose proof (L1 O1 (fun k _ => agree_refl O1 k)) as R1.
          exact (nodup_app_disj _ _ _ q ND (node_trace_poss uo bo O1 f n s t1 _ R1 q y Hy)
                   (calls_poss r _ _ _ _ Hc)). }
      { injection E0 as <- <-. destruct Hsf. }
      { injection E0 as <- <-. destruct Hsf. }
Qed.

End Sim.

Print Assumptions sim.

(* ══ THE MODULE'S OWN EXECUTION ═══════════════════════════════════════ *)

(* The locals a function is entered with: the call's operands, the last
   pushed last; every other local 0. *)
Definition floc (np : nat) (stk : list Z) (i : Z) : Z :=
  if (0 <=? i) && (i <? Z.of_nat np) then nth (np - 1 - Z.to_nat i) stk 0 else 0.

Definition frame (np : nat) (y : cst) : cst := mkC (floc np (cstk y)) [] (cmem y) (cglo y) 0%nat.

Definition end_state (o : outcome) : option cst :=
  match o with
  | ONext s | OBr _ s | ORet s => Some s
  | _ => None
  end.

Lemma end_outst : forall o s, end_state o = Some s -> outst o s.
Proof.
  intros o s Hs. destruct o; cbn [end_state] in Hs; try discriminate Hs; injection Hs as <-; reflexivity.
Qed.

Definition take_ans (sf : cst) : ans := (cmem sf, cglo sf, fun k => nth k (cstk sf) 0).

(* What a function's end hands back to a call that takes `nr` values. *)
Definition hand (nr : nat) (r : option (trace * outcome)) : option ans :=
  match r with
  | Some (_, o') =>
      match end_state o' with
      | Some sf => if (nr <=? length (cstk sf))%nat then Some (take_ans sf) else None
      | None => None
      end
  | None => None
  end.

Section Fun.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* The environment: for the execution of the function reached through the
   calls numbered `path` (the innermost first), what `memory.size`,
   `memory.grow` and the imports answer, and which function a call through
   the table goes to. *)
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.

Fixpoint mfun (d : nat) (fuel : nat) (path : list nat) (f : Z) (s0 : cst) : option (trace * outcome) :=
  match d with
  | 0%nat => None
  | S d' =>
      match trees f with
      | None => None
      | Some tree =>
          Some (mrun uo bo (Env path)
                 (fun n y =>
                    match n with
                    | NCall _ x np nr =>
                        if 0 <=? x then
                          match trees x with
                          | Some _ => hand nr (mfun d' fuel (cev y :: path) x (frame np y))
                          | None => Some (omem (Env path) (cev y), cglo y, oval (Env path) (cev y))
                          end
                        else
                          if existsb (Z.eqb (Tgt path (cev y))) tbl
                          then hand nr (mfun d' fuel (cev y :: path) (Tgt path (cev y))
                                          (frame (np - 1) (with_stk y (tl (cstk y)))))
                          else None
                    | _ => None
                    end)
                 fuel tree s0)
      end
  end.

Hypothesis Hnd : forall g t, trees g = Some t -> NoDup (poss t).

Theorem mfun_exec : forall d fuel path f s0 tr o sf,
  mfun d fuel path f s0 = Some (tr, o) -> outst o sf ->
  exists Or, exec_r uo bo trees tbl d f Or fuel s0 tr o.
Proof using Hnd.
  induction d as [|d IH]; intros fuel path f s0 tr o sf Em Hsf; [discriminate Em |].
  cbn [mfun] in Em. destruct (trees f) as [tree|] eqn:Et; [| discriminate Em].
  injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  destruct (sim uo bo (Env path) Hd fuel tree s0 tr o sf (Hnd f tree Et) Em Hsf (Env path)) as (Or & A & L & C).
  exists Or. cbn [exec_r]. exists tree. split; [exact Et |].
  split; [apply L; intros k _; apply agree_refl |].
  intros q x np nr y Hc Hy.
  destruct (C q x np nr y Hy Hc) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
  split; [exact Hnp |].
  unfold Hd in Ha. cbv beta iota in Ha.
  destruct (0 <=? x) eqn:Ex.
  - apply Z.leb_le in Ex. destruct (trees x) as [tx|] eqn:Etx.
    + left. split; [exact Ex |].
      unfold hand in Ha.
      destruct (mfun d fuel (cev y :: path) x (frame np y)) as [[tr' o']|] eqn:Ef; [| discriminate Ha].
      destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
      destruct (nr <=? length (cstk sf'))%nat eqn:Enr; [| discriminate Ha]. injection Ha as <-.
      destruct (IH fuel (cev y :: path) x (frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
      exists O', fuel, (frame np y), tr', o', sf'.
      split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
      * unfold entered, frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
        intros i Hi. unfold floc.
        replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
          by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
        rewrite Nat2Z.id. reflexivity.
      * unfold handed_back, take_ans in *. cbn [fst snd] in B1, B2, B3.
        split; [exact B1 |]. split; [exact B2 |].
        intros ->. apply Nat.leb_le in Enr. rewrite B3.
        destruct (cstk sf') as [|v rest]; [cbn [length] in Enr; lia |]. exists rest. reflexivity.
    + right. right. split; [exact Ex |]. split; [reflexivity |].
      injection Ha as <-. cbn [fst snd] in B2. exact B2.
  - apply Z.leb_gt in Ex. right. left. split; [exact Ex |].
    destruct (existsb (Z.eqb (Tgt path (cev y))) tbl) eqn:Et'; [| discriminate Ha].
    apply existsb_exists in Et'. destruct Et' as (t0 & Hin & Eq0). apply Z.eqb_eq in Eq0.
    unfold hand in Ha.
    destruct (mfun d fuel (cev y :: path) (Tgt path (cev y)) (frame (np - 1) (with_stk y (tl (cstk y)))))
      as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (nr <=? length (cstk sf'))%nat eqn:Enr; [| discriminate Ha]. injection Ha as <-.
    destruct (IH fuel (cev y :: path) (Tgt path (cev y)) (frame (np - 1) (with_stk y (tl (cstk y)))) tr' o' sf' Ef
                (end_outst _ _ Ee)) as (O' & He').
    exists (Tgt path (cev y)), O', fuel, (frame (np - 1) (with_stk y (tl (cstk y)))), tr', o', sf'.
    split; [rewrite Eq0; exact Hin |]. split; [exact He' |].
    unfold frame. cbn [cmem cglo with_stk]. split; [reflexivity |]. split; [reflexivity |].
    split; [exact (end_outst _ _ Ee) |].
    unfold take_ans in B1, B2. cbn [fst snd] in B1, B2. split; [exact B1 | exact B2].
Qed.

End Fun.

Print Assumptions mfun_exec.
