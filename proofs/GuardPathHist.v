(* Almide trust spine — the surroundings of a path's run, built as the run goes.

   GuardPath.v's machine (`qrun`) is run in SURROUNDINGS fixed beforehand:
   the globals and the memory under each number, what each allocation
   returned, what each forgetting left. Its theorems hold for every choice
   of them. To use those theorems for a run of an actual machine, the
   surroundings have to be made from that run: memory number 3 is the memory
   the machine had after the third event, and so on.

   A run of an actual machine gives them one event at a time, so they are
   built by extension, and this file says extension is harmless: a run of
   the path machine reads its surroundings only at numbers its own events
   have reached (`hrun_agree`). Surroundings that agree up to there give the
   same run.

   Nothing here is about WebAssembly; GuardWasmRef.v gives the machine and
   GuardPathAdequate.v the correspondence. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath.
Import ListNotations.
Open Scope Z_scope.

Record hist : Type := mkH {
  hG : nat -> Z -> Z;          (* the globals under each number *)
  hmem : nat -> Z -> Z -> Z;   (* the memory under each number, as each load opcode reads it *)
  hret : nat -> Z;             (* what the allocation at each event returned *)
  hhav : nat -> Z -> Z;        (* what the forgetting at each event left in each local *)
  hjv : nat -> Z               (* and on the stack *)
}.

Section Hist.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Definition hstep (H : hist) : pin -> pconf -> option pconf :=
  qstep (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo.

Definition hrun (H : hist) : list pin -> pconf -> option pconf :=
  qrun (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo.

Definition cver (c : pconf) : nat := let '(_, _, v, _, _, _) := c in v.

(* The numbers of the memory and of the globals now read are numbers of
   events that happened. *)
Definition cwf (c : pconf) : Prop :=
  let '(_, _, v, mv, gv, _) := c in (mv <= v)%nat /\ (gv <= v)%nat.

(* `H'` is `H` up to event `n`: the globals and the memory under every number
   up to `n`, and what every event before `n` left. *)
Definition agree (n : nat) (H H' : hist) : Prop :=
  (forall k, (k <= n)%nat -> hG H' k = hG H k /\ hmem H' k = hmem H k)
  /\ (forall k, (k < n)%nat -> hret H' k = hret H k /\ hhav H' k = hhav H k /\ hjv H' k = hjv H k).

Lemma agree_refl : forall n H, agree n H H.
Proof. intros n H. split; intros k _; repeat split; reflexivity. Qed.

Lemma agree_le : forall n m H H', agree m H H' -> (n <= m)%nat -> agree n H H'.
Proof.
  intros n m H H' [A B] Hle. split; intros k Hk; [apply A | apply B]; lia.
Qed.

Lemma agree_trans : forall n H1 H2 H3, agree n H1 H2 -> agree n H2 H3 -> agree n H1 H3.
Proof.
  intros n H1 H2 H3 [A1 B1] [A2 B2]. split; intros k Hk.
  - destruct (A1 k Hk) as [E1 E2]. destruct (A2 k Hk) as [E3 E4].
    split; [rewrite E3; exact E1 | rewrite E4; exact E2].
  - destruct (B1 k Hk) as (E1 & E2 & E3). destruct (B2 k Hk) as (E4 & E5 & E6).
    split; [rewrite E4; exact E1 |]. split; [rewrite E5; exact E2 | rewrite E6; exact E3].
Qed.

Lemma hstep_mono : forall H i c c',
  hstep H i c = Some c' -> (cver c <= cver c')%nat /\ (cwf c -> cwf c').
Proof.
  intros H i [[[[[loc stk] v] mv] gv] log] c' Hs. unfold hstep in Hs.
  destruct i; cbn [qstep] in Hs;
    repeat match type of Hs with
           | match ?s with _ => _ end = Some _ => destruct s; try discriminate Hs
           | (if ?b then _ else _) = Some _ => destruct b; try discriminate Hs
           end;
    injection Hs as <-; cbn [cver cwf];
    repeat match goal with |- context [if ?b then _ else _] => destruct b end;
    (split; [lia | intros [A B]; split; lia]).
Qed.

Lemma hrun_mono : forall H ws c c',
  hrun H ws c = Some c' -> (cver c <= cver c')%nat /\ (cwf c -> cwf c').
Proof.
  intros H ws. induction ws as [|i r IH]; intros c c' Hr; unfold hrun in Hr; cbn [qrun] in Hr.
  - injection Hr as <-. split; [lia | auto].
  - destruct (qstep (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo i c) as [c1|] eqn:E1;
      [| discriminate Hr].
    destruct (hstep_mono H i c c1 E1) as [L1 W1].
    destruct (IH c1 c' Hr) as [L2 W2].
    split; [lia | auto].
Qed.

(* One step reads the surroundings only at numbers its own event reaches. *)
Lemma hstep_agree : forall H H' i c c',
  hstep H i c = Some c' -> cwf c -> agree (cver c') H H' -> hstep H' i c = Some c'.
Proof.
  intros H H' i [[[[[loc stk] v] mv] gv] log] c' Hs [Wm Wg] [A B].
  unfold hstep in *.
  destruct i; cbn [qstep] in Hs |- *;
    repeat match type of Hs with
           | match ?s with _ => _ end = Some _ => destruct s; try discriminate Hs
           | (if ?b then _ else _) = Some _ => destruct b eqn:?; try discriminate Hs
           end;
    injection Hs as <-; cbn [cver] in A, B;
    try reflexivity.
  - (* global.get *)
    destruct (A gv ltac:(lia)) as [E _]. rewrite E. reflexivity.
  - (* load *)
    destruct (A mv ltac:(lia)) as [_ E]. rewrite E. reflexivity.
  - (* the allocator *)
    destruct (B v ltac:(lia)) as (E & _ & _). rewrite E. reflexivity.
  - (* a forgetting *)
    destruct (B v ltac:(lia)) as (_ & E1 & E2). rewrite E1, E2. reflexivity.
Qed.

(* A run reads them only at numbers its events reach: surroundings that agree
   up to where it ends give the same run. *)
Lemma hrun_agree : forall H H' ws c c',
  hrun H ws c = Some c' -> cwf c -> agree (cver c') H H' -> hrun H' ws c = Some c'.
Proof.
  intros H H' ws. induction ws as [|i r IH]; intros c c' Hr Hw Ha; unfold hrun in *; cbn [qrun] in Hr |- *.
  - exact Hr.
  - destruct (qstep (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo i c) as [c1|] eqn:E1;
      [| discriminate Hr].
    destruct (hstep_mono H i c c1 E1) as [L1 W1].
    destruct (hrun_mono H r c1 c' Hr) as [L2 _].
    pose proof (hstep_agree H H' i c c1 E1 Hw (agree_le _ _ H H' Ha L2)) as E1'.
    unfold hstep in E1'. rewrite E1'.
    exact (IH c1 c' Hr (W1 Hw) Ha).
Qed.

Lemma hrun_app : forall H ws1 ws2 c,
  hrun H (ws1 ++ ws2) c
  = match hrun H ws1 c with Some c1 => hrun H ws2 c1 | None => None end.
Proof.
  intros H ws1. induction ws1 as [|i r IH]; intros ws2 c; unfold hrun in *; cbn [app qrun].
  - reflexivity.
  - destruct (qstep (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo i c) as [c1|]; [apply IH | reflexivity].
Qed.

(* One more instruction at the end of a run. *)
Lemma hrun_snoc : forall H ws i c c1 c',
  hrun H ws c = Some c1 -> hstep H i c1 = Some c' -> hrun H (ws ++ [i]) c = Some c'.
Proof.
  intros H ws i c c1 c' Hr Hs. rewrite hrun_app, Hr. unfold hrun, hstep in *. cbn [qrun]. rewrite Hs. reflexivity.
Qed.

End Hist.
