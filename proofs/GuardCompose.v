(* Almide trust spine — through the calls.

   GuardWrites.v's `keeps_others` is about ONE function and leaves what the
   calls it makes do to memory to the reader: "whatever a call leaves, it
   leaves those bytes so", for every call the oracle could answer. This file
   takes that premise apart and, for the calls of functions that are
   themselves judged, discharges it:

     `ckept`             GuardWrites.v's `kept` with the premise said of
                         the calls the RUN MAKES, each where it is made: the
                         call (or `memory.grow`) the run meets at a place,
                         come to in a state, leaves the bytes asked about as
                         that state had them. A tree with no call has no
                         such premise.

     `writes_kept_calls` so a function whose every writing instruction is
                         judged changes no byte outside the blocks its own
                         calls of the allocator returned and at or above the
                         heap's start, when each call it makes leaves those
                         bytes as it found them.

     `exec`              an execution of a function in which every call is
                         accounted for: a call of the allocator leaves the
                         bytes asked about alone (the allocator's contract,
                         a premise), and every other call is itself an
                         execution -- of the callee's own tree, entered with
                         the memory the call was come to, ended in a state,
                         whose memory is what the caller goes on with.

     `exec_keeps`        in such an execution, of a function whose tree and
                         whose callees' trees, all the way down, have every
                         writing instruction judged: the bytes asked about
                         are, in every state of the function's run and in
                         the state it ends in, what they were when it was
                         entered. By induction on the depth of the calls.

   What is NOT here: `exec` is this file's account of a call (the callee's
   run starts from the caller's memory and hands its memory back); that the
   machine's call is that -- arguments, results and globals handed over as
   the instruction says -- is not derived from a semantics of modules, and
   only memory is tied between the two runs. An execution in which a call
   does not return is not an `exec`. The allocator's contract is a premise
   at every call of it, at every depth. A callee that is imported, called
   through a table, or not judged has no `exec`. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardWrites.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHERE A TREE MEETS A CALL ═════════════════════════════════════════ *)

(* The places of a tree where memory may change behind the tree's own
   instructions: a call, with the function called (a negative number for a
   call through a table), and `memory.grow` (`None`). *)
Fixpoint events1 (n : node) : list (nat * option Z) :=
  match n with
  | NCall p x _ _ => [(p, Some x)]
  | NOther p _ _ wm => if wm then [(p, None)] else []
  | NBlock _ _ body => flat_map events1 body
  | NLoop _ _ body => flat_map events1 body
  | NIf _ _ _ thn els => flat_map events1 thn ++ flat_map events1 els
  | _ => []
  end.

Definition events (ns : list node) : list (nat * option Z) := flat_map events1 ns.

Lemma events_first : forall n r e, In e (events1 n) -> In e (events (n :: r)).
Proof. intros n r e H. unfold events. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma events_rest : forall n r e, In e (events r) -> In e (events (n :: r)).
Proof. intros n r e H. unfold events in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma events_one : forall n e, In e (events [n]) -> In e (events1 n).
Proof. intros n e H. unfold events in H. cbn [flat_map] in H. rewrite app_nil_r in H. exact H. Qed.

(* ══ WHAT A RUN LEAVES ALONE, CALL BY CALL ═════════════════════════════ *)

Section KeptCalls.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.
Variable P : Z -> Prop.
Variable m0 : Z -> Z.

(* Every call the run meets leaves the bytes asked about as it found them. *)
Definition quiet (ns : list node) (t : trace) : Prop :=
  forall q e y, In (q, e) (events ns) -> In (q, y) t ->
  forall x, P x -> omem O (cev y) x = cmem y x.

Definition list_ckept (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  agrees P m0 s ->
  (forall q i y, In (q, i) (plains ns) -> In (q, y) t -> misses P i y) ->
  quiet ns t ->
  (forall q y, In (q, y) t -> agrees P m0 y) /\ (forall s', outst o s' -> agrees P m0 s').

Definition node_ckept (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) ->
  agrees P m0 s ->
  (forall q i y, In (q, i) (plains1 n) -> In (q, y) t -> misses P i y) ->
  (forall q e y, In (q, e) (events1 n) -> In (q, y) t -> forall x, P x -> omem O (cev y) x = cmem y x) ->
  (forall q y, In (q, y) t -> agrees P m0 y) /\ (forall s', outst o s' -> agrees P m0 s').

Lemma node_ckept_step : forall f, list_ckept f -> node_ckept f.
Proof.
  intros f IH n s t o E Hs Hm Hq.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
      subst s1. intros x Hx. rewrite <- (Hs x Hx).
      apply (pstep1_mem uo bo i s s' Ei x).
      intros lo n Ew. exact (Hm pos i s (or_introl eq_refl) (or_introl eq_refl) lo n Ew x Hx).
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) tb ob Eb Hs
                (fun q i y Hi Hy => Hm q i y Hi (or_intror Hy))
                (fun q e y He Hy => Hq q e y He (or_intror Hy))) as [He Ho].
    split.
    + intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
    + intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & _).
      exact (agrees_mem P m0 sb s' Em (Ho sb Hsb)).
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    assert (Hleave : forall t' o', ((pos, s) :: tb, leave res (cstk s) ob) = (t', o') ->
              (forall q i y, In (q, i) (plains1 (NLoop pos res body)) -> In (q, y) t' -> misses P i y) ->
              (forall q e y, In (q, e) (events1 (NLoop pos res body)) -> In (q, y) t' ->
                 forall x, P x -> omem O (cev y) x = cmem y x) ->
              (forall q y, In (q, y) t' -> agrees P m0 y) /\ (forall s', outst o' s' -> agrees P m0 s')).
    { intros t' o' E' Hm' Hq'. injection E' as <- <-.
      destruct (IH body (with_stk s []) tb ob Eb Hs
                  (fun q i y Hi Hy => Hm' q i y Hi (or_intror Hy))
                  (fun q e y He Hy => Hq' q e y He (or_intror Hy))) as [He Ho].
      split.
      - intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      - intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & _).
        exact (agrees_mem P m0 sb s' Em (Ho sb Hsb)). }
    destruct ob as [sb | [|l] sb | sb | |]; try exact (Hleave t o E Hm Hq).
    (* a branch to the loop: its body once more *)
    clear Hleave.
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E as <- <-.
    destruct (IH body (with_stk s []) tb (OBr 0 sb) Eb Hs
                (fun q i y Hi Hy => Hm q i y Hi (or_intror (in_or_app _ _ _ (or_introl Hy))))
                (fun q e y He Hy => Hq q e y He (or_intror (in_or_app _ _ _ (or_introl Hy))))) as [He Ho].
    destruct (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' Er (Ho sb eq_refl)
                (fun q i y Hi Hy => Hm q i y (plains_one _ _ Hi)
                                      (or_intror (in_or_app _ _ _ (or_intror Hy))))
                (fun q e y He0 Hy => Hq q e y (events_one _ _ He0)
                                      (or_intror (in_or_app _ _ _ (or_intror Hy))))) as [He' Ho'].
    split; [| exact Ho'].
    intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs |].
    apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He q y Hy) | exact (He' q y Hy)].
  - (* an `if` *)
    destruct (cstk s) as [|c st].
    + injection E as <- <-. split.
      * intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
      * intros s' Ho. cbn [outst] in Ho. contradiction.
    + destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
      injection E as <- <-.
      assert (Hsub : forall e, In e (plains (if u32 c =? 0 then els else thn)) ->
                               In e (plains1 (NIf pos res he thn els))).
      { intros e Hi. change (In e (plains thn ++ plains els)). apply in_or_app.
        destruct (u32 c =? 0); [right | left]; exact Hi. }
      assert (Hsube : forall e, In e (events (if u32 c =? 0 then els else thn)) ->
                                In e (events1 (NIf pos res he thn els))).
      { intros e Hi. change (In e (events thn ++ events els)). apply in_or_app.
        destruct (u32 c =? 0); [right | left]; exact Hi. }
      destruct (IH _ (with_stk s []) tb ob Eb Hs
                  (fun q i y Hi Hy => Hm q i y (Hsub _ Hi) (or_intror Hy))
                  (fun q e y He0 Hy => Hq q e y (Hsube _ He0) (or_intror Hy))) as [He Ho].
      split.
      * intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      * intros s' Hs'. destruct (leave_outst res st ob s' Hs') as (sb & Hsb & _ & Em & _).
        exact (agrees_mem P m0 sb s' Em (Ho sb Hsb)).
  - (* `br` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `br_if` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; split;
      try (intros q y [Eq | []]; injection Eq as _ <-; exact Hs).
    + intros s' Ho. cbn [outst] in Ho. contradiction.
    + intros s' Ho. destruct (u32 c =? 0); cbn [outst] in Ho; subst s'; exact Hs.
  - (* `br_table` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; split;
      try (intros q y [Eq | []]; injection Eq as _ <-; exact Hs).
    + intros s' Ho. cbn [outst] in Ho. contradiction.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `return` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. subst s'. exact Hs.
  - (* `unreachable` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. cbn [outst] in Ho. contradiction.
  - (* a call: the run meets it here, in `s` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. intros x Hx. cbn [cmem].
      rewrite (Hq pos (Some fx) s (or_introl eq_refl) (or_introl eq_refl) x Hx). exact (Hs x Hx).
  - (* `memory.size`, `memory.grow` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. intros x Hx. cbn [cmem]. destruct wm; [| exact (Hs x Hx)].
      rewrite (Hq pos None s (or_introl eq_refl) (or_introl eq_refl) x Hx). exact (Hs x Hx).
Qed.

Theorem ckept : forall f, list_ckept f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr Hs Hm Hq; cbn [run] in Hr.
  - injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; contradiction].
  - destruct ns as [|n r].
    + injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        destruct (node_ckept_step f IH n s t1 (ONext s2) E1 Hs
                    (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) (in_or_app _ _ _ (or_introl Hy)))
                    (fun q e y He Hy => Hq q e y (events_first n r _ He) (in_or_app _ _ _ (or_introl Hy))))
          as [He1 Ho1].
        destruct (IH r s2 t2 o2 E2 (Ho1 s2 eq_refl)
                    (fun q i y Hi Hy => Hm q i y (plains_rest n r _ Hi) (in_or_app _ _ _ (or_intror Hy)))
                    (fun q e y He Hy => Hq q e y (events_rest n r _ He) (in_or_app _ _ _ (or_intror Hy))))
          as [He2 Ho2].
        split; [| exact Ho2].
        intros q y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He1 q y Hy) | exact (He2 q y Hy)].
      * injection Hr as <- <-.
        exact (node_ckept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)
                 (fun q e y He Hy => Hq q e y (events_first n r _ He) Hy)).
      * injection Hr as <- <-.
        exact (node_ckept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)
                 (fun q e y He Hy => Hq q e y (events_first n r _ He) Hy)).
      * injection Hr as <- <-.
        exact (node_ckept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)
                 (fun q e y He Hy => Hq q e y (events_first n r _ He) Hy)).
      * injection Hr as <- <-.
        exact (node_ckept_step f IH n s t1 _ E1 Hs (fun q i y Hi Hy => Hm q i y (plains_first n r _ Hi) Hy)
                 (fun q e y He Hy => Hq q e y (events_first n r _ He) Hy)).
Qed.

End KeptCalls.

Print Assumptions ckept.

(* ══ ONE FUNCTION, ITS CALLS ONE BY ONE ════════════════════════════════ *)

(* `keeps_others` with its premise about calls said of the calls the run
   makes: each leaves the bytes asked about as the state it was come to in
   had them. *)
Definition keeps_through (alloc H0 : Z) (tree : list node) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    quiet O P tree tr ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_calls : forall alloc H0 tree J,
  covered tree J = true ->
  Forall (judged alloc H0 tree) J ->
  keeps_through alloc H0 tree.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hq Hsp Hfresh Hlow.
  apply (ckept uo bo O P (cmem s) fuel tree s tr o Hr (fun x _ => eq_refl)); [| exact Hq].
  intros q i y Hi Hy lo n Ew x Hx Hin.
  unfold covered in Hcov. rewrite forallb_forall in Hcov. specialize (Hcov (q, i) Hi). cbn [fst snd] in Hcov.
  rewrite (wrange_writer i (cstk y) (lo, n) Ew) in Hcov.
  unfold named in Hcov. destruct (last_of i) as [fi|] eqn:El; [| discriminate Hcov].
  apply existsb_exists in Hcov. destruct Hcov as ([q' fi'] & Hc & Eq). cbn [fst snd] in Eq.
  apply andb_prop in Eq. destruct Eq as [Eq Ef]. apply Nat.eqb_eq in Eq. apply fin_eqb_eq in Ef. subst q' fi'.
  rewrite Forall_forall in HJ. pose proof (HJ (q, fi) Hc) as Hj. unfold judged in Hj. cbn [fst snd] in Hj.
  destruct (wrange_crange i fi (cstk y) lo n El Ew) as [Hn Hc'].
  destruct (Hj uo bo O fuel s tr o Hr y Hy Hn) as (lo' & n' & Hc'' & Hsafe).
  rewrite Hc' in Hc''. injection Hc'' as <- <-.
  destruct (Hsafe Hsp x Hin) as [Hf | Hl].
  - exact (Hfresh x Hx Hf).
  - specialize (Hlow x Hx). lia.
Qed.

Print Assumptions writes_kept_calls.

(* A function that makes no call and has every write judged: no premise
   about calls is left, and none about the allocator (it calls none). Every
   byte at or above the heap's start is, in every state of every run, what
   it was. *)
Theorem silent_keeps : forall alloc H0 tree J,
  covered tree J = true ->
  Forall (judged alloc H0 tree) J ->
  events tree = [] ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    in_space O alloc tree tr ->
    (forall x, ~ in_fresh O alloc tree tr x) ->
    (forall q y, In (q, y) tr -> forall x, H0 <= x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, H0 <= x -> cmem s' x = cmem s x).
Proof.
  intros alloc H0 tree J Hcov HJ Hev uo bo O fuel s tr o Hr Hsp Hfr.
  apply (writes_kept_calls alloc H0 tree J Hcov HJ uo bo O fuel s tr o (fun x => H0 <= x) Hr).
  - intros q e y He. rewrite Hev in He. contradiction.
  - exact Hsp.
  - intros x _. exact (Hfr x).
  - intros x Hx. exact Hx.
Qed.

(* ══ THROUGH THE CALLS ═════════════════════════════════════════════════ *)

Section Exec.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable alloc : Z.
Variable H0 : Z.

(* The functions accounted for: each with its tree. *)
Variable trees : Z -> option (list node).

(* The bytes asked about. *)
Variable P : Z -> Prop.

(* An execution of function `g`, calls nested at most `d` deep: a run of its
   tree in which the blocks its own calls of the allocator returned lie in
   the address space and hold none of the bytes asked about, and every call
   it makes is accounted for --
     of the allocator: it leaves the bytes asked about as it found them;
     of any other function: an execution of that function, one level less
     deep, entered with the memory the call was come to and ended in a
     state whose memory is the memory the caller goes on with.
   A tree with `memory.grow` has no execution. *)
Fixpoint exec (d : nat) (g : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) : Prop :=
  match d with
  | 0%nat => False
  | S d' =>
      exists tree,
        trees g = Some tree
        /\ run uo bo Or fuel tree s = (tr, o)
        /\ in_space Or alloc tree tr
        /\ (forall x, P x -> ~ in_fresh Or alloc tree tr x)
        /\ (forall q e y, In (q, e) (events tree) -> In (q, y) tr ->
              match e with
              | None => False
              | Some x =>
                  (x = alloc /\ forall z, P z -> omem Or (cev y) z = cmem y z)
                  \/ exists O' fuel' s' tr' o' sf,
                       exec d' x O' fuel' s' tr' o'
                       /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
              end)
  end.

(* Every function accounted for has every writing instruction judged. *)
Hypothesis Hjudged : forall g tree, trees g = Some tree ->
  exists J, covered tree J = true /\ Forall (judged alloc H0 tree) J.

Hypothesis Hlow : forall x, P x -> H0 <= x.

Theorem exec_keeps : forall d g Or fuel s tr o,
  exec d g Or fuel s tr o ->
  (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
  /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).
Proof.
  induction d as [|d IH]; intros g Or fuel s tr o He; cbn [exec] in He; [contradiction |].
  destruct He as (tree & Ht & Hr & Hsp & Hfr & Hc).
  destruct (Hjudged g tree Ht) as (J & Hcov & HJ).
  apply (writes_kept_calls alloc H0 tree J Hcov HJ uo bo Or fuel s tr o P Hr); [| exact Hsp | exact Hfr | exact Hlow].
  intros q e y Hev Hy x Hx. specialize (Hc q e y Hev Hy).
  destruct e as [c|]; [| contradiction].
  destruct Hc as [[_ Ha] | (O' & fuel' & s' & tr' & o' & sf & Hex & Em & Hout & Eo)].
  - exact (Ha x Hx).
  - destruct (IH c O' fuel' s' tr' o' Hex) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
Qed.

End Exec.

Print Assumptions exec_keeps.

Print Assumptions silent_keeps.
