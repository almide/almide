(* GuardPartBounded.v -- THE SAME EXECUTION IN A MEMORY THAT ENDS.

   GuardWasmRef.v's reference run and GuardPartModExec.v's execution of a
   module have a memory with no end: a load or a store at any address goes
   through. An engine's memory has a size, and an access past it traps.

   HERE the same two executions are defined in a memory that has a size:

     in_mem e i s    the bytes instruction `i` reads or writes in state `s`
                     are among the first `e` bytes (a load, a store: the
                     address, the offset and the width; `memory.copy`,
                     `memory.fill`: both ranges). An instruction that touches
                     no memory is in any.
     bnode sz nd     the node runner `nd`, but an instruction that is not
                     control and is not `in_mem (sz (cev s))` TRAPS, leaving
                     the event it stands at. `sz k`: how many bytes memory has
                     when `k` calls have returned -- told, as the answers of
                     `memory.size` and `memory.grow` are told (the model does
                     not compute them).
     runb            GuardWasmRef.v's `run` so bounded (calls answered by the
                     same table).
     mfunb           GuardPartModExec.v's `mfun` so bounded, every called
                     function's own execution bounded too (`Sz path k`: the
                     size in the execution reached through `path`).

   AND WHAT IS PROVED of them (`cutoff b r`: `b` is `r`, or `b` ends in a trap
   and its events are those of `r` up to one of them):

     runb_cut        the bounded run of a list is the reference run of it, or
                     the reference run cut off in a trap at one of its events.
     mfunb_cut       the same of a module's execution, through its calls.
     runb_same,      a bounded execution that does not end in a trap IS the
     mfunb_same      unbounded one: the same events, the same end.
     cutoff_events      every event of a bounded execution is an event of the
                     unbounded one (what lets a statement about the events of
                     the unbounded execution be read of the bounded one).
     runb_within     when, at every event of the reference run that stands at
                     an instruction of the list that is not control, the
                     instruction is in memory, the bounded run is the
                     reference run.

   NOT SAID:
   - WHICH event a cut execution stops at. `runb_within` says the bounded run
     is whole when every access of the list's own instructions is in memory;
     that the cut is at the FIRST access that is not is not stated.
   - that `sz` is the size an engine's memory has. It is told. A statement
     that needs "memory has at least so many bytes throughout" asks it of
     `sz` as a premise (an engine's memory does not shrink).
   - anything of `memory.grow`'s answer and `sz` agreeing: both are told.
   - anything of the bytes a CALLED function touches, in `runb` (its calls are
     answered by the table); `mfunb` bounds the called functions' own
     executions with their own sizes.
   - `runb_within` of a module's execution through its calls (it is of one
     list, calls answered by the table). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardPartModExec.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHAT AN INSTRUCTION TOUCHES ═══════════════════════════════════════ *)

(* The bytes `i` reads or writes in `s` are among the first `e`. With too few
   operands the instruction touches nothing (the step itself then fails); so
   does an opcode GuardWindow.v's `width` gives no width (no load and no store
   an engine has: the reference step reads or writes no byte for it). *)
Definition in_mem (e : Z) (i : plain) (s : cst) : bool :=
  match i with
  | QLoad op off =>
      match cstk s, width op with
      | a :: _, Some w => u32 a + off + w <=? e
      | _, _ => true
      end
  | QStore op off =>
      match cstk s, width op with
      | _ :: a :: _, Some w => u32 a + off + w <=? e
      | _, _ => true
      end
  | QCopy =>
      match cstk s with
      | n :: sr :: d :: _ => (u32 d + u32 n <=? e) && (u32 sr + u32 n <=? e)
      | _ => true
      end
  | QFill =>
      match cstk s with
      | n :: _ :: d :: _ => u32 d + u32 n <=? e
      | _ => true
      end
  | _ => true
  end.

(* ══ A LIST RUN, GIVEN HOW ONE INSTRUCTION RUNS ════════════════════════ *)

Definition runner : Type := (list node -> cst -> trace * outcome) -> node -> cst -> trace * outcome.

(* GuardWasmRef.v's `run` and GuardPartModExec.v's `mrun` are this, of their
   own node runners (`grun_run`, `grun_mrun`). *)
Fixpoint grun (nd : runner) (fuel : nat) (ns : list node) (s : cst) {struct fuel} : trace * outcome :=
  match fuel with
  | 0%nat => ([], OFuel)
  | S f =>
      match ns with
      | [] => ([], ONext s)
      | n :: r =>
          let '(t1, o1) := nd (grun nd f) n s in
          match o1 with
          | ONext s' => let '(t2, o2) := grun nd f r s' in (t1 ++ t2, o2)
          | _ => (t1, o1)
          end
      end
  end.

Lemma grun_S : forall nd f n r s,
  grun nd (S f) (n :: r) s =
  let '(t1, o1) := nd (grun nd f) n s in
  match o1 with
  | ONext s' => let '(t2, o2) := grun nd f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end.
Proof. reflexivity. Qed.

(* The node runner `nd` in a memory of `sz (cev s)` bytes. *)
Definition bnode (sz : nat -> Z) (nd : runner) : runner :=
  fun rec n s =>
    match n with
    | NPlain pos i => if in_mem (sz (cev s)) i s then nd rec n s else ([(pos, s)], OTrap)
    | _ => nd rec n s
    end.

(* `b` is `r`, or `b` ends in a trap and its events are `r`'s up to one of
   them. *)
Definition cutoff (b r : trace * outcome) : Prop :=
  b = r \/ (snd b = OTrap /\ exists pre ev post, fst r = pre ++ ev :: post /\ fst b = pre ++ [ev]).

Lemma cutoff_events : forall b r, cutoff b r -> forall e, In e (fst b) -> In e (fst r).
Proof.
  intros b r [E | (_ & pre & ev & post & Er & Eb)] e He.
  - rewrite <- E. exact He.
  - rewrite Eb in He. rewrite Er. apply in_app_or in He. apply in_or_app.
    destruct He as [He | He]; [left; exact He |].
    right. destruct He as [He | []]. left. exact He.
Qed.

Lemma cutoff_same : forall b r, cutoff b r -> snd b <> OTrap -> b = r.
Proof.
  intros b r [E | (Eo & _)] Hn; [exact E | contradiction].
Qed.

(* The list run of two node runners, the second of which runs an instruction
   as the first does or cuts it off. *)
Lemma grun_cut : forall nd ndb : runner,
  (forall rec recb, (forall ns s, cutoff (recb ns s) (rec ns s)) -> forall n s, cutoff (ndb recb n s) (nd rec n s)) ->
  forall f ns s, cutoff (grun ndb f ns s) (grun nd f ns s).
Proof.
  intros nd ndb HN. induction f as [|f IH]; intros ns s.
  - left. reflexivity.
  - destruct ns as [|n r]; [left; reflexivity |].
    rewrite (grun_S ndb), (grun_S nd).
    destruct (ndb (grun ndb f) n s) as [tb1 ob1] eqn:Eb.
    destruct (nd (grun nd f) n s) as [t1 o1] eqn:Er.
    pose proof (HN (grun nd f) (grun ndb f) IH n s) as Hn. rewrite Eb, Er in Hn.
    destruct Hn as [E | (Eo & pre & ev & post & Et & Etb)].
    + injection E as E1 E2. subst tb1 ob1.
      destruct o1 as [s' | l s' | s' | |]; cbv beta iota; try (left; reflexivity).
      destruct (grun ndb f r s') as [tb2 ob2] eqn:Eb2.
      destruct (grun nd f r s') as [t2 o2] eqn:Er2.
      pose proof (IH r s') as Hr. rewrite Eb2, Er2 in Hr.
      destruct Hr as [E | (Eo & pre & ev & post & Et & Etb)].
      * injection E as E1 E2. subst tb2 ob2. left. reflexivity.
      * cbn [fst snd] in Eo, Et, Etb. subst ob2 t2 tb2. right. cbn [fst snd]. split; [reflexivity |].
        exists (t1 ++ pre), ev, post. split; apply app_assoc.
    + cbn [fst snd] in Eo, Et, Etb. subst ob1 t1 tb1. right.
      destruct o1 as [s' | l s' | s' | |]; cbv beta iota.
      * destruct (grun nd f r s') as [t2 o2]. cbn [fst snd]. split; [reflexivity |].
        exists pre, ev, (post ++ t2). split; [| reflexivity].
        rewrite <- app_assoc. reflexivity.
      * cbn [fst snd]. split; [reflexivity |]. exists pre, ev, post. split; reflexivity.
      * cbn [fst snd]. split; [reflexivity |]. exists pre, ev, post. split; reflexivity.
      * cbn [fst snd]. split; [reflexivity |]. exists pre, ev, post. split; reflexivity.
      * cbn [fst snd]. split; [reflexivity |]. exists pre, ev, post. split; reflexivity.
Qed.

Section Bounded.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* ══ ONE LIST, ITS CALLS ANSWERED BY A TABLE ═══════════════════════════ *)

Lemma node_run_ext : forall O rec rec',
  (forall ns s, rec ns s = rec' ns s) -> forall n s, node_run uo bo O rec n s = node_run uo bo O rec' n s.
Proof.
  intros O rec rec' H n s.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm]; cbn [node_run]; try reflexivity.
  - rewrite (H body (with_stk s [])). reflexivity.
  - rewrite (H body (with_stk s [])).
    destruct (rec' body (with_stk s [])) as [t o].
    destruct o as [s' | l s' | s' | |]; try reflexivity.
    destruct l as [|l]; [| reflexivity].
    cbv beta iota.
    rewrite (H [NLoop pos res body] (with_stk s' (cstk s))). reflexivity.
  - destruct (cstk s) as [|c st]; [reflexivity |].
    cbv beta iota.
    rewrite (H (if u32 c =? 0 then els else thn) (with_stk s [])). reflexivity.
Qed.

Lemma run_S : forall O f n r s,
  run uo bo O (S f) (n :: r) s =
  let '(t1, o1) := node_run uo bo O (run uo bo O f) n s in
  match o1 with
  | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end.
Proof. reflexivity. Qed.

Lemma grun_run : forall O f ns s, grun (node_run uo bo O) f ns s = run uo bo O f ns s.
Proof.
  intros O. induction f as [|f IH]; intros ns s; [reflexivity |].
  destruct ns as [|n r]; [reflexivity |].
  rewrite grun_S, run_S.
  rewrite (node_run_ext O (grun (node_run uo bo O) f) (run uo bo O f) IH n s).
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1].
  destruct o1 as [s' | l s' | s' | |]; try reflexivity.
  cbv beta iota.
  rewrite (IH r s'). reflexivity.
Qed.

(* An instruction of the bounded machine, against the same instruction of the
   unbounded one, when what they run inside is so related. *)
Lemma bnode_cut : forall sz O rec recb,
  (forall ns s, cutoff (recb ns s) (rec ns s)) ->
  forall n s, cutoff (bnode sz (node_run uo bo O) recb n s) (node_run uo bo O rec n s).
Proof.
  intros sz O rec recb H n s.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm]; cbn [bnode node_run]; try (left; reflexivity).
  - (* an instruction that is not control *)
    destruct (in_mem (sz (cev s)) i s); [left; reflexivity |].
    right. cbn [fst snd]. split; [reflexivity |]. exists [], (pos, s), []. split; reflexivity.
  - (* block *)
    destruct (recb body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (rec body (with_stk s [])) as [t o] eqn:Er.
    pose proof (H body (with_stk s [])) as Hc. rewrite Eb, Er in Hc.
    destruct Hc as [E | (Eo & pre & ev & post & Et & Etb)].
    + injection E as E1 E2. subst tb ob. left. reflexivity.
    + cbn [fst snd] in Eo, Et, Etb. subst ob t tb. right. cbn [fst snd leave]. split; [reflexivity |].
      exists ((pos, s) :: pre), ev, post. split; reflexivity.
  - (* loop *)
    destruct (recb body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (rec body (with_stk s [])) as [t o] eqn:Er.
    pose proof (H body (with_stk s [])) as Hc. rewrite Eb, Er in Hc.
    destruct Hc as [E | (Eo & pre & ev & post & Et & Etb)].
    + injection E as E1 E2. subst tb ob.
      destruct o as [s' | l s' | s' | |]; try (left; reflexivity).
      destruct l as [|l]; [| left; reflexivity].
      cbv beta iota.
      destruct (recb [NLoop pos res body] (with_stk s' (cstk s))) as [tb2 ob2] eqn:Eb2.
      destruct (rec [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2] eqn:Er2.
      pose proof (H [NLoop pos res body] (with_stk s' (cstk s))) as Hc. rewrite Eb2, Er2 in Hc.
      destruct Hc as [E | (Eo & pre & ev & post & Et & Etb)].
      * injection E as E1 E2. subst tb2 ob2. left. reflexivity.
      * cbn [fst snd] in Eo, Et, Etb. subst ob2 t2 tb2. right. cbn [fst snd]. split; [reflexivity |].
        exists ((pos, s) :: t ++ pre), ev, post.
        split; cbn [app]; f_equal; apply app_assoc.
    + cbn [fst snd] in Eo, Et, Etb. subst ob t tb. right.
      destruct o as [s' | l s' | s' | |]; cbn [fst snd leave].
      * split; [reflexivity |]. exists ((pos, s) :: pre), ev, post. split; reflexivity.
      * destruct l as [|l]; cbv beta iota.
        -- destruct (rec [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2]. cbn [fst snd].
           split; [reflexivity |]. exists ((pos, s) :: pre), ev, (post ++ t2). split; [| reflexivity].
           cbn [app]. f_equal. rewrite <- app_assoc. reflexivity.
        -- cbn [fst snd]. split; [reflexivity |]. exists ((pos, s) :: pre), ev, post. split; reflexivity.
      * split; [reflexivity |]. exists ((pos, s) :: pre), ev, post. split; reflexivity.
      * split; [reflexivity |]. exists ((pos, s) :: pre), ev, post. split; reflexivity.
      * split; [reflexivity |]. exists ((pos, s) :: pre), ev, post. split; reflexivity.
  - (* if *)
    destruct (cstk s) as [|c st]; [left; reflexivity |].
    cbv beta iota.
    destruct (recb (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (rec (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o] eqn:Er.
    pose proof (H (if u32 c =? 0 then els else thn) (with_stk s [])) as Hc. rewrite Eb, Er in Hc.
    destruct Hc as [E | (Eo & pre & ev & post & Et & Etb)].
    + injection E as E1 E2. subst tb ob. left. reflexivity.
    + cbn [fst snd] in Eo, Et, Etb. subst ob t tb. right. cbn [fst snd leave]. split; [reflexivity |].
      exists ((pos, s) :: pre), ev, post. split; reflexivity.
Qed.

(* GuardWasmRef.v's `run` in a memory of `sz (cev s)` bytes. *)
Definition runb (sz : nat -> Z) (O : orc) (fuel : nat) (ns : list node) (s : cst) : trace * outcome :=
  grun (bnode sz (node_run uo bo O)) fuel ns s.

Theorem runb_cut : forall sz O fuel ns s, cutoff (runb sz O fuel ns s) (run uo bo O fuel ns s).
Proof.
  intros sz O fuel ns s. unfold runb. rewrite <- (grun_run O fuel ns s).
  apply grun_cut. intros rec recb H n s0. exact (bnode_cut sz O rec recb H n s0).
Qed.

Theorem runb_same : forall sz O fuel ns s tb ob,
  runb sz O fuel ns s = (tb, ob) -> ob <> OTrap -> run uo bo O fuel ns s = (tb, ob).
Proof.
  intros sz O fuel ns s tb ob E Hn.
  pose proof (runb_cut sz O fuel ns s) as Hc. rewrite E in Hc.
  symmetry. exact (cutoff_same _ _ Hc Hn).
Qed.

(* ── every access of the list's own instructions in memory: the bounded run
      is the reference run ── *)

(* At every event of `t` that stands at an instruction of `ps`, that
   instruction is in memory. *)
Definition all_in (sz : nat -> Z) (ps : list (nat * plain)) (t : trace) : Prop :=
  forall pos sx i, In (pos, sx) t -> In (pos, i) ps -> in_mem (sz (cev sx)) i sx = true.

Lemma all_in_incl : forall sz ps ps' t t',
  all_in sz ps t -> incl ps' ps -> incl t' t -> all_in sz ps' t'.
Proof.
  intros sz ps ps' t t' H Hp Ht pos sx i Hi Hq. exact (H pos sx i (Ht _ Hi) (Hp _ Hq)).
Qed.

(* One instruction, when what it runs inside is the same under the premise. *)
Lemma bnode_within : forall sz O rec recb,
  (forall ns s, all_in sz (plains ns) (fst (rec ns s)) -> recb ns s = rec ns s) ->
  forall n s, all_in sz (plains1 n) (fst (node_run uo bo O rec n s)) ->
    bnode sz (node_run uo bo O) recb n s = node_run uo bo O rec n s.
Proof.
  intros sz O rec recb H n s.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm]; cbn [bnode node_run plains1]; try (intros _; reflexivity).
  - (* an instruction that is not control *)
    intros Ha. rewrite (Ha pos s i (or_introl eq_refl) (or_introl eq_refl)). reflexivity.
  - (* block *)
    destruct (rec body (with_stk s [])) as [t o] eqn:Er. cbn [fst]. intros Ha.
    rewrite (H body (with_stk s [])); [rewrite Er; reflexivity |].
    rewrite Er. cbn [fst]. unfold plains.
    apply (all_in_incl sz _ _ _ _ Ha); [apply incl_refl | apply incl_tl, incl_refl].
  - (* loop *)
    destruct (rec body (with_stk s [])) as [t o] eqn:Er.
    assert (Hb : all_in sz (flat_map plains1 body) (fst (match o with
                   | OBr 0%nat s' =>
                       let '(t', o') := rec [NLoop pos res body] (with_stk s' (cstk s)) in ((pos, s) :: t ++ t', o')
                   | _ => ((pos, s) :: t, leave res (cstk s) o)
                   end)) -> recb body (with_stk s []) = (t, o)).
    { intros Ha. rewrite (H body (with_stk s [])); [exact Er |].
      rewrite Er. cbn [fst]. unfold plains.
      apply (all_in_incl sz _ _ _ _ Ha); [apply incl_refl |].
      destruct o as [s' | l s' | s' | |]; cbn [fst]; try (apply incl_tl, incl_refl).
      destruct l as [|l]; [| cbn [fst]; apply incl_tl, incl_refl].
      destruct (rec [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2]. cbn [fst].
      apply incl_tl, incl_appl, incl_refl. }
    intros Ha. rewrite (Hb Ha). clear Hb.
    destruct o as [s' | l s' | s' | |]; try reflexivity.
    destruct l as [|l]; [| reflexivity].
    revert Ha. cbv beta iota.
    destruct (rec [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2] eqn:Er2. cbn [fst]. intros Ha.
    rewrite (H [NLoop pos res body] (with_stk s' (cstk s))); [rewrite Er2; reflexivity |].
    rewrite Er2. cbn [fst]. unfold plains. cbn [flat_map plains1]. rewrite app_nil_r.
    apply (all_in_incl sz _ _ _ _ Ha); [apply incl_refl | apply incl_tl, incl_appr, incl_refl].
  - (* if *)
    destruct (cstk s) as [|c st]; [intros _; reflexivity |].
    cbv beta iota.
    destruct (rec (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o] eqn:Er. cbn [fst]. intros Ha.
    rewrite (H (if u32 c =? 0 then els else thn) (with_stk s [])); [rewrite Er; reflexivity |].
    rewrite Er. cbn [fst]. unfold plains.
    apply (all_in_incl sz _ _ _ _ Ha); [| apply incl_tl, incl_refl].
    destruct (u32 c =? 0); [apply incl_appr, incl_refl | apply incl_appl, incl_refl].
Qed.

Theorem runb_within : forall sz O fuel ns s,
  all_in sz (plains ns) (fst (run uo bo O fuel ns s)) -> runb sz O fuel ns s = run uo bo O fuel ns s.
Proof.
  intros sz O. unfold runb.
  induction fuel as [|f IH]; intros ns s; [intros _; reflexivity |].
  destruct ns as [|n r]; [intros _; reflexivity |].
  rewrite grun_S, run_S.
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1. cbv beta iota.
  assert (Hn : all_in sz (plains (n :: r)) (fst (match o1 with
                 | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
                 | _ => (t1, o1)
                 end)) ->
               bnode sz (node_run uo bo O) (grun (bnode sz (node_run uo bo O)) f) n s = (t1, o1)).
  { intros Ha. rewrite (bnode_within sz O (run uo bo O f) (grun (bnode sz (node_run uo bo O)) f) IH n s); [exact E1 |].
    rewrite E1. cbn [fst].
    apply (all_in_incl sz _ _ _ _ Ha).
    - unfold plains. cbn [flat_map]. apply incl_appl, incl_refl.
    - destruct o1 as [s' | l s' | s' | |]; cbn [fst]; try apply incl_refl.
      destruct (run uo bo O f r s') as [t2 o2]. cbn [fst]. apply incl_appl, incl_refl. }
  intros Ha. rewrite (Hn Ha). clear Hn.
  destruct o1 as [s' | l s' | s' | |]; try reflexivity.
  revert Ha. cbv beta iota.
  destruct (run uo bo O f r s') as [t2 o2] eqn:E2. cbn [fst]. intros Ha.
  rewrite (IH r s'); [rewrite E2; reflexivity |].
  rewrite E2. cbn [fst].
  apply (all_in_incl sz _ _ _ _ Ha).
  - unfold plains. cbn [flat_map]. apply incl_appr, incl_refl.
  - apply incl_appr, incl_refl.
Qed.

(* ══ A MODULE'S EXECUTION, THROUGH ITS CALLS ═══════════════════════════ *)

Lemma mnode_ext : forall E H rec rec',
  (forall ns s, rec ns s = rec' ns s) -> forall n s, mnode uo bo E H rec n s = mnode uo bo E H rec' n s.
Proof.
  intros E H rec rec' Hr n s.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm]; cbn [mnode];
    try exact (node_run_ext E rec rec' Hr _ s).
  destruct (H (NCall pos x np nr) s) as [a|]; [| reflexivity].
  exact (node_run_ext (const_orc a) rec rec' Hr _ s).
Qed.

Lemma mrun_S : forall E H f n r s,
  mrun uo bo E H (S f) (n :: r) s =
  let '(t1, o1) := mnode uo bo E H (mrun uo bo E H f) n s in
  match o1 with
  | ONext s' => let '(t2, o2) := mrun uo bo E H f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end.
Proof. reflexivity. Qed.

Lemma grun_mrun : forall E H f ns s, grun (mnode uo bo E H) f ns s = mrun uo bo E H f ns s.
Proof.
  intros E H. induction f as [|f IH]; intros ns s; [reflexivity |].
  destruct ns as [|n r]; [reflexivity |].
  rewrite grun_S, mrun_S.
  rewrite (mnode_ext E H (grun (mnode uo bo E H) f) (mrun uo bo E H f) IH n s).
  destruct (mnode uo bo E H (mrun uo bo E H f) n s) as [t1 o1].
  destruct o1 as [s' | l s' | s' | |]; try reflexivity.
  cbv beta iota.
  rewrite (IH r s'). reflexivity.
Qed.

(* A call answered as in the unbounded machine, or not at all. *)
Lemma mnode_cut : forall sz E H Hb rec recb,
  (forall n s, Hb n s = H n s \/ Hb n s = None) ->
  (forall ns s, cutoff (recb ns s) (rec ns s)) ->
  forall n s, cutoff (bnode sz (mnode uo bo E Hb) recb n s) (mnode uo bo E H rec n s).
Proof.
  intros sz E H Hb rec recb HH Hr n s.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm];
    try (match goal with |- cutoff (bnode _ _ _ ?m _) _ => exact (bnode_cut sz E rec recb Hr m s) end).
  cbn [bnode mnode].
  destruct (HH (NCall pos x np nr) s) as [Eh | Eh]; rewrite Eh.
  - destruct (H (NCall pos x np nr) s) as [a|]; left; reflexivity.
  - destruct (H (NCall pos x np nr) s) as [a|]; [| left; reflexivity].
    right. cbn [fst snd node_run]. split; [reflexivity |]. exists [], (pos, s), []. split; reflexivity.
Qed.

(* Two ends of a called function, the second the first or the first cut off:
   what they hand back to the call. *)
Definition cutoff_opt (b r : option (trace * outcome)) : Prop :=
  match b, r with
  | Some b', Some r' => cutoff b' r'
  | None, None => True
  | _, _ => False
  end.

Lemma hand_cut : forall nr b r, cutoff_opt b r -> hand nr b = hand nr r \/ hand nr b = None.
Proof.
  intros nr b r Hc.
  destruct b as [[tb ob]|]; destruct r as [[t o]|]; cbn [cutoff_opt] in Hc; try contradiction.
  - destruct Hc as [E | (Eo & _)].
    + left. rewrite E. reflexivity.
    + right. cbn [snd] in Eo. subst ob. reflexivity.
  - left. reflexivity.
Qed.

Section Fun.

Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.

(* How many bytes memory has, in the execution reached through the calls
   numbered `path`, when `k` of its calls have returned. *)
Variable Sz : list nat -> nat -> Z.

(* GuardPartModExec.v's `mfun`, every function's own execution in a memory
   that ends. *)
Fixpoint mfunb (d : nat) (fuel : nat) (path : list nat) (f : Z) (s0 : cst) : option (trace * outcome) :=
  match d with
  | 0%nat => None
  | S d' =>
      match trees f with
      | None => None
      | Some tree =>
          Some (grun (bnode (Sz path)
                        (mnode uo bo (Env path)
                           (fun n y =>
                              match n with
                              | NCall _ x np nr =>
                                  if 0 <=? x then
                                    match trees x with
                                    | Some _ => hand nr (mfunb d' fuel (cev y :: path) x (frame np y))
                                    | None => Some (omem (Env path) (cev y), cglo y, oval (Env path) (cev y))
                                    end
                                  else
                                    if existsb (Z.eqb (Tgt path (cev y))) tbl
                                    then hand nr (mfunb d' fuel (cev y :: path) (Tgt path (cev y))
                                                    (frame (np - 1) (with_stk y (tl (cstk y)))))
                                    else None
                              | _ => None
                              end)))
                  fuel tree s0)
      end
  end.

Theorem mfunb_cut : forall d fuel path f s0,
  cutoff_opt (mfunb d fuel path f s0) (mfun uo bo trees tbl Env Tgt d fuel path f s0).
Proof.
  induction d as [|d IH]; intros fuel path f s0; [exact I |].
  cbn [mfunb mfun]. destruct (trees f) as [tree|]; [| exact I].
  cbn [cutoff_opt]. rewrite <- grun_mrun.
  apply grun_cut. intros rec recb Hr n s.
  apply mnode_cut; [| exact Hr].
  intros n0 y.
  destruct n0 as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls dd | pos | pos
                 | pos x np nr | pos np nr wm]; try (left; reflexivity).
  cbv beta iota.
  destruct (0 <=? x).
  - destruct (trees x) as [tx|]; [| left; reflexivity].
    exact (hand_cut nr _ _ (IH fuel (cev y :: path) x (frame np y))).
  - destruct (existsb (Z.eqb (Tgt path (cev y))) tbl); [| left; reflexivity].
    exact (hand_cut nr _ _ (IH fuel (cev y :: path) (Tgt path (cev y)) (frame (np - 1) (with_stk y (tl (cstk y)))))).
Qed.

(* A bounded execution that does not end in a trap is the module's own. *)
Theorem mfunb_same : forall d fuel path f s0 tb ob,
  mfunb d fuel path f s0 = Some (tb, ob) -> ob <> OTrap ->
  mfun uo bo trees tbl Env Tgt d fuel path f s0 = Some (tb, ob).
Proof.
  intros d fuel path f s0 tb ob E Hn.
  pose proof (mfunb_cut d fuel path f s0) as Hc. rewrite E in Hc. revert Hc.
  destruct (mfun uo bo trees tbl Env Tgt d fuel path f s0) as [r|]; cbn [cutoff_opt]; intros Hc; [| contradiction].
  rewrite (cutoff_same _ _ Hc Hn). reflexivity.
Qed.

(* Every event of a bounded execution is an event of the module's own. *)
Theorem mfunb_events : forall d fuel path f s0 tb ob tr o,
  mfunb d fuel path f s0 = Some (tb, ob) ->
  mfun uo bo trees tbl Env Tgt d fuel path f s0 = Some (tr, o) ->
  forall e, In e tb -> In e tr.
Proof.
  intros d fuel path f s0 tb ob tr o Eb Er e He.
  pose proof (mfunb_cut d fuel path f s0) as Hc. rewrite Eb, Er in Hc. cbn [cutoff_opt] in Hc.
  exact (cutoff_events _ _ Hc e He).
Qed.

End Fun.

End Bounded.

Print Assumptions runb_cut.
Print Assumptions runb_same.
Print Assumptions runb_within.
Print Assumptions mfunb_cut.
Print Assumptions mfunb_same.
Print Assumptions mfunb_events.
