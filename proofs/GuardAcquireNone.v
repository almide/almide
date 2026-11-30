(* Almide trust spine — the acquire rule over the WHOLE record of a frame, and
   a frame NO certificates make it accept.

   GuardAcquire.v's `acquire_named` judges the certificates it is given, for
   the acquires it is given: which acquires of the record got a certificate
   of which kind was the proposer's split, and when the proposer gave none,
   that was the proposer's word. This file closes both.

   THE RULE, as it is frozen (`acquire_frame`). `E` is every named acquire
   of the frame, in the record's order; certificate number i is acquire
   number i's. The kernel finds the calls of the rc_inc routine itself
   (`inc_calls`), and a certificate names its call by its place in that
   list:

     AOne h a c            a window from byte `a` to the end of call `c`,
                           that hands the call the holder `h`, a holder the
                           acquire's name stands for (GuardAcquire.v's
                           `cert_ok`, `aname`);
     ATwo l k np a n1 c f fb
                           the share taken on what another call handed back
                           (`rcert_ok`): the first window is `n1` bytes from
                           `a`, the second runs from there to the end of
                           call `c`, and `l` is the local the acquire names;

   every window lies within `W` bytes of the end of its call; and no two
   acquires share a call, unless the record holds them as one alternative
   and their windows come out of the two arms of one `if` (`shares_ok`,
   unchanged).

   THE REFUSAL (`acquire_none`). The kernel tries EVERY window within `W`
   bytes of every rc_inc call itself (GuardReleaseNone.v's `istarts`), and
   keeps, per acquire, the calls it may take (`aallowed`): one a window
   shows is handed a holder its name stands for, or one a second window
   hands what a call before left, some operand of which was the local's
   value (this over-approximates `rcert_ok`: whether the function called
   hands its parameter back is not asked, so the refusal holds for every
   function body a certificate could name). The refusal is a set of
   acquires, checked: no two of them are listed as an alternative, so the
   rule gives them different calls; and the calls they may take, all
   together, are fewer than the acquires. `acquire_none_sound`: then
   `acquire_frame` is false of every list of certificates.

   What this does NOT say: that no certificate with a longer window exists
   (the bound is part of the rule as frozen); that the frame is wrong; nor
   that a frame with no such set has certificates.

   Not here, and so trusted: what GuardAcquire.v lists (the body, the rc_inc
   routine's index, the named acquires, the alternatives). *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease GuardSigs GuardReleaseNone.
Import ListNotations.
Open Scope Z_scope.

(* ── the calls of the rc_inc routine, found by the kernel ── *)

(* Every `call inc` of the body: the byte its instruction starts at and how
   many bytes it takes (`None` when an instruction is not read). *)
Fixpoint inc_calls (fuel : nat) (inc : Z) (bs : list Z) (pos : nat) : option (list (nat * nat)) :=
  match fuel with
  | O => None
  | S k =>
      match bs with
      | [] => Some []
      | op :: r =>
          match step1x bs with
          | None => None
          | Some rest =>
              let used := (length bs - length rest)%nat in
              let hit :=
                if op =? 16 then
                  match uleb 5 r with
                  | Some (x, _) => x =? inc
                  | None => false
                  end
                else false in
              match inc_calls k inc rest (pos + used) with
              | Some cs => Some (if hit then (pos, used) :: cs else cs)
              | None => None
              end
          end
      end
  end.

(* ── the rule over the whole record ── *)

Inductive acert : Type :=
  | AOne (h : holder) (a : nat) (c : nat)
  | ATwo (l : Z) (k np a n1 : nat) (c : nat) (f : Z) (fb : list Z).

Definition acall (x : acert) : nat :=
  match x with
  | AOne _ _ c => c
  | ATwo _ _ _ _ _ c _ _ => c
  end.

(* The certificate as GuardAcquire.v's `shares_ok` reads it: a holder, the
   byte its last window starts at, that window's length. *)
Definition aplace (calls : list (nat * nat)) (x : acert) : cert :=
  match x with
  | AOne h a c =>
      match nth_error calls c with
      | Some (p, u) => (h, a, (p + u - a)%nat)
      | None => (h, a, O)
      end
  | ATwo l _ _ a n1 c _ _ =>
      match nth_error calls c with
      | Some (p, u) => (HLocal l, (a + n1)%nat, (p + u - (a + n1))%nat)
      | None => (HLocal l, (a + n1)%nat, O)
      end
  end.

Definition acert_ok (W : nat) (alloc inc : Z) (body : list Z) (calls : list (nat * nat))
                    (n : Z) (x : acert) : bool :=
  match x with
  | AOne h a c =>
      match nth_error calls c with
      | Some (p, u) =>
          (a <=? p)%nat && (p + u - a <=? W)%nat
          && aname h n
          && cert_ok alloc inc body (h, a, (p + u - a)%nat)
      | None => false
      end
  | ATwo l k np a n1 c f fb =>
      match nth_error calls c with
      | Some (p, u) =>
          (a + n1 <=? p)%nat && (p + u - a <=? W)%nat
          && (l =? n) && (n <? 2684354560)
          && starts (S (length body)) body (a + n1)
          && rcert_ok alloc inc body (l, k, np, a, n1, (p + u - (a + n1))%nat, f, fb)
      | None => false
      end
  end.

Fixpoint acerts_ok (W : nat) (alloc inc : Z) (body : list Z) (calls : list (nat * nat))
                   (E : list Z) (xs : list acert) : bool :=
  match E, xs with
  | [], [] => true
  | n :: r, x :: s => acert_ok W alloc inc body calls n x && acerts_ok W alloc inc body calls r s
  | _, _ => false
  end.

Definition acquire_frame (W : nat) (alloc inc : Z) (body : list Z) (E : list Z)
                         (xs : list acert) (ps : list (nat * nat)) : bool :=
  match inc_calls (S (length body)) inc body O with
  | Some calls =>
      acerts_ok W alloc inc body calls E xs
      && shares_ok body ps O (map (aplace calls) xs)
  | None => false
  end.

(* What one certificate says, in GuardAcquire.v's own checks (`node_sound`
   and `rcert_sound` say the rest in the machine's terms). *)
Definition asays (alloc inc : Z) (body : list Z) (calls : list (nat * nat))
                 (n : Z) (x : acert) : Prop :=
  match x with
  | AOne h a c =>
      exists p u,
        nth_error calls c = Some (p, u)
        /\ aname h n = true
        /\ cert_ok alloc inc body (h, a, (p + u - a)%nat) = true
  | ATwo l k np a n1 c f fb =>
      exists p u,
        nth_error calls c = Some (p, u)
        /\ l = n
        /\ rcert_ok alloc inc body (l, k, np, a, n1, (p + u - (a + n1))%nat, f, fb) = true
  end.

Lemma acert_says : forall W alloc inc body calls n x,
  acert_ok W alloc inc body calls n x = true -> asays alloc inc body calls n x.
Proof.
  intros W alloc inc body calls n x H. unfold acert_ok in H. unfold asays.
  destruct x as [h a c | l k np a n1 c f fb].
  - destruct (nth_error calls c) as [[p u]|]; [| discriminate H].
    apply andb_prop in H. destruct H as [H Hc].
    apply andb_prop in H. destruct H as [_ Hn].
    exists p, u. split; [reflexivity |]. split; [exact Hn | exact Hc].
  - destruct (nth_error calls c) as [[p u]|]; [| discriminate H].
    apply andb_prop in H. destruct H as [H Hc].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [_ Hl]. apply Z.eqb_eq in Hl.
    exists p, u. split; [reflexivity |]. split; [exact Hl | exact Hc].
Qed.

Lemma acerts_forall2 : forall W alloc inc body calls E xs,
  acerts_ok W alloc inc body calls E xs = true ->
  Forall2 (fun n x => acert_ok W alloc inc body calls n x = true) E xs.
Proof.
  intros W alloc inc body calls. induction E as [|n r IH]; intros [|x s] H;
    cbn [acerts_ok] in H; try discriminate H.
  - constructor.
  - apply andb_prop in H. destruct H as [H1 H2]. constructor; [exact H1 | exact (IH s H2)].
Qed.

(* An accepted frame: the kernel's own list of calls, a certificate per named
   acquire of the record, in the record's order, each saying what `asays`
   says; and no two share a call but as `shares_ok` allows. *)
Theorem acquire_frame_sound : forall W alloc inc body E xs ps,
  acquire_frame W alloc inc body E xs ps = true ->
  exists calls,
    inc_calls (S (length body)) inc body O = Some calls
    /\ Forall2 (asays alloc inc body calls) E xs
    /\ shares_ok body ps O (map (aplace calls) xs) = true.
Proof.
  intros W alloc inc body E xs ps H. unfold acquire_frame in H.
  destruct (inc_calls (S (length body)) inc body O) as [calls|]; [| discriminate H].
  apply andb_prop in H. destruct H as [Hc Hs].
  exists calls. split; [reflexivity |]. split; [| exact Hs].
  pose proof (acerts_forall2 W alloc inc body calls E xs Hc) as HF.
  clear Hc Hs.
  induction HF as [|n x E' xs' Hx _ IH]; [constructor |].
  constructor; [| exact IH].
  exact (acert_says W alloc inc body calls n x Hx).
Qed.

Print Assumptions acquire_frame_sound.

(* ── every window, tried by the kernel ── *)

Definition ashown (alloc inc : Z) (bs : list Z) : option view :=
  match pdeco alloc (S (length bs + 0)) bs [] [] with
  | Some (ws, FCall f) =>
      if f =? inc then
        match prun ws (mkP [] [] [] O O O []) with
        | Some s =>
            match pstk s with
            | t :: _ => Some (penv s, pmem s, pglo s, t)
            | [] => None
            end
        | None => None
        end
      else None
  | _ => None
  end.

Lemma node_shown : forall alloc inc bs h,
  node_ok alloc inc bs h = true ->
  exists e m g t, ashown alloc inc bs = Some (e, m, g, t) /\ held h e m g t = true.
Proof.
  intros alloc inc bs h H. unfold node_ok in H. unfold ashown.
  destruct (pdeco alloc (S (length bs + 0)) bs [] []) as [[ws f]|]; [| discriminate H].
  destruct f as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. rewrite Hf.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|]; [| discriminate H].
  destruct (pstk s) as [|t rr]; [discriminate H |].
  exists (penv s), (pmem s), (pglo s), t. split; [reflexivity | exact H].
Qed.

Definition ahcands (n : Z) (t : ptm) : list holder :=
  HLocal n :: HCell (n - 2684354560) 12 :: HGlobal (n - 3221225472)
  :: match t with
     | XM _ _ off _ => [HCell n off]
     | _ => []
     end.

Definition afits (n : Z) (x : view) : bool :=
  let '(e, m, g, t) := x in
  existsb (fun h => aname h n && held h e m g t) (ahcands n t).

Lemma afits_complete : forall h n e m g t,
  aname h n = true -> held h e m g t = true -> afits n (e, m, g, t) = true.
Proof.
  intros h n e m g t Hn Hh. unfold afits. apply existsb_exists.
  assert (Hin : In h (ahcands n t)).
  { destruct h as [l | l off | x]; cbn [aname] in Hn.
    - apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst l.
      cbn [ahcands]. left. reflexivity.
    - apply orb_prop in Hn. destruct Hn as [Hn | Hn].
      + apply andb_prop in Hn. destruct Hn as [Hn _].
        apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst l.
        cbn [held] in Hh.
        destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
          try discriminate Hh.
        apply andb_prop in Hh. destruct Hh as [Hh _].
        apply andb_prop in Hh. destruct Hh as [Hh _].
        apply andb_prop in Hh. destruct Hh as [_ Hoff]. apply Z.eqb_eq in Hoff. subst off1.
        cbn [ahcands]. right. right. right. left. reflexivity.
      + apply andb_prop in Hn. destruct Hn as [Hn Hoff].
        apply andb_prop in Hn. destruct Hn as [Hn _].
        apply andb_prop in Hn. destruct Hn as [Hl _].
        apply Z.eqb_eq in Hl. apply Z.eqb_eq in Hoff. subst n off.
        cbn [ahcands]. right. left. f_equal. lia.
    - apply andb_prop in Hn. destruct Hn as [Hn _].
      apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst n.
      cbn [ahcands]. right. right. left. f_equal. lia. }
  exists h. split; [exact Hin |]. rewrite Hn, Hh. reflexivity.
Qed.

(* A window within `W` bytes of the call's end shows the call is handed a
   holder the name stands for. *)
Definition fits1 (W : nat) (alloc inc : Z) (body : list Z) (sts : list nat) (n : Z)
                 (p u : nat) : bool :=
  existsb (fun a =>
             if (a <=? p)%nat && (p + u - a <=? W)%nat then
               match ashown alloc inc (sub body a (p + u - a)) with
               | Some x => afits n x
               | None => false
               end
             else false) sts.

(* The second window of a share taken on what a call handed back: from byte
   `m` to the call's end, on a stack that holds what the call before left. *)
Definition second_ok (alloc inc : Z) (body : list Z) (m p u : nat) : bool :=
  let w2 := sub body m (p + u - m) in
  match pdeco alloc (S (length w2 + 0)) w2 [] [] with
  | Some (ws, FCall g) =>
      (g =? inc)
      && match prun ws (mkP [] [XJ O] [] 1 O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => ptm_eqb t (XJ O)
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

(* Its first window: from `a` to `m`, ending in a call some operand of which
   is what local `n` holds. *)
Definition first_ok (alloc : Z) (body : list Z) (n : Z) (a m : nat) : bool :=
  let w1 := sub body a (m - a) in
  match pdeco alloc (S (length w1 + 0)) w1 [] [] with
  | Some (ws, FCall _) =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s => existsb (fun t => ptm_eqb t (plook (penv s) n)) (pstk s)
      | None => false
      end
  | _ => false
  end.

Definition fits2 (W : nat) (alloc inc : Z) (body : list Z) (sts : list nat) (n : Z)
                 (p u : nat) : bool :=
  if n <? 2684354560 then
    existsb (fun m =>
               if (m <=? p)%nat && (p + u - m <=? W)%nat then
                 if second_ok alloc inc body m p u then
                   existsb (fun a =>
                              if (a <=? m)%nat && (p + u - a <=? W)%nat
                              then first_ok alloc body n a m else false) sts
                 else false
               else false) sts
  else false.

(* The calls an acquire named `n` may take. *)
Definition aallowed (W : nat) (alloc inc : Z) (body : list Z) (sts : list nat)
                    (calls : list (nat * nat)) (n : Z) : list nat :=
  filter (fun c =>
            match nth_error calls c with
            | Some (p, u) =>
                if fits1 W alloc inc body sts n p u then true
                else fits2 W alloc inc body sts n p u
            | None => false
            end) (seq 0 (length calls)).

Lemma aallowed_complete : forall W alloc inc body calls n x,
  acert_ok W alloc inc body calls n x = true ->
  In (acall x) (aallowed W alloc inc body (istarts (S (length body)) body O) calls n).
Proof.
  intros W alloc inc body calls n x H. unfold aallowed. apply filter_In.
  unfold acert_ok in H.
  destruct x as [h a c | l k np a n1 c f fb]; cbn [acall].
  - destruct (nth_error calls c) as [[p u]|] eqn:Ec; [| discriminate H].
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite Ec. discriminate.
    + cbv beta. try rewrite Ec. cbv iota.
      apply andb_prop in H. destruct H as [H Hc].
      apply andb_prop in H. destruct H as [H Hn].
      apply andb_prop in H. destruct H as [Hap HW].
      unfold cert_ok in Hc.
      apply andb_prop in Hc. destruct Hc as [Hc Hnode].
      apply andb_prop in Hc. destruct Hc as [_ Hst].
      destruct (node_shown alloc inc (sub body a (p + u - a)) h Hnode) as (e & m & g & t & Hsh & Hh).
      assert (F1 : fits1 W alloc inc body (istarts (S (length body)) body O) n p u = true).
      { unfold fits1. apply existsb_exists. exists a. split.
        - exact (starts_in (S (length body)) body a O Hst).
        - rewrite Hap, HW. cbn [andb]. rewrite Hsh. exact (afits_complete h n e m g t Hn Hh). }
      rewrite F1. reflexivity.
  - destruct (nth_error calls c) as [[p u]|] eqn:Ec; [| discriminate H].
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite Ec. discriminate.
    + cbv beta. try rewrite Ec. cbv iota.
      destruct (fits1 W alloc inc body (istarts (S (length body)) body O) n p u); [reflexivity |].
      apply andb_prop in H. destruct H as [H Hr].
      apply andb_prop in H. destruct H as [H Hsm].
      apply andb_prop in H. destruct H as [H Hlt].
      apply andb_prop in H. destruct H as [H Hl].
      apply andb_prop in H. destruct H as [Hmp HW].
      apply Z.eqb_eq in Hl. subst l.
      apply Nat.leb_le in Hmp. apply Nat.leb_le in HW.
      unfold rcert_ok in Hr.
      apply andb_prop in Hr. destruct Hr as [Hr H2].
      apply andb_prop in Hr. destruct Hr as [Hr H1].
      apply andb_prop in Hr. destruct Hr as [Hr _].
      apply andb_prop in Hr. destruct Hr as [Hr _].
      apply andb_prop in Hr. destruct Hr as [Hr _].
      apply andb_prop in Hr. destruct Hr as [_ Hsa].
      unfold fits2. rewrite Hlt.
      apply existsb_exists. exists (a + n1)%nat. split.
      * exact (starts_in (S (length body)) body (a + n1) O Hsm).
      * assert (E1 : ((a + n1 <=? p)%nat && (p + u - (a + n1) <=? W)%nat) = true).
        { apply andb_true_intro. split; [apply Nat.leb_le; lia | apply Nat.leb_le; lia]. }
        rewrite E1.
        assert (E2 : second_ok alloc inc body (a + n1) p u = true).
        { unfold second_ok. cbv zeta. exact H2. }
        rewrite E2.
        apply existsb_exists. exists a. split.
        -- exact (starts_in (S (length body)) body a O Hsa).
        -- assert (E3 : ((a <=? a + n1)%nat && (p + u - a <=? W)%nat) = true).
           { apply andb_true_intro. split; [apply Nat.leb_le; lia | apply Nat.leb_le; lia]. }
           rewrite E3.
           unfold first_ok. cbv zeta.
           replace (a + n1 - a)%nat with n1 by lia.
           destruct (pdeco alloc (S (length (sub body a n1) + 0)) (sub body a n1) [] []) as [[ws1 f1]|];
             [| discriminate H1].
           destruct f1 as [| | off1 w1 | off1 w1 | g1]; try discriminate H1.
           apply andb_prop in H1. destruct H1 as [_ H1].
           destruct (prun ws1 (mkP [] [] [] O O O [])) as [s|]; [| discriminate H1].
           destruct (nth_error (pstk s) (np - 1 - k)) as [t|] eqn:En; [| discriminate H1].
           apply existsb_exists. exists t. split; [exact (nth_error_In _ _ En) | exact H1].
Qed.

(* ── acquires the rule gives different calls ── *)

(* `xs` number acquires (their places in the record's order), each before
   the next ones, and no two of them are listed as an alternative. *)
Fixpoint alone (ps : list (nat * nat)) (xs : list nat) : bool :=
  match xs with
  | [] => true
  | i :: r => forallb (fun j => (i <? j)%nat && negb (pair_in i j ps)) r && alone ps r
  end.

Definition aallowed_all (W : nat) (alloc inc : Z) (body : list Z) (calls : list (nat * nat))
                        (E : list Z) (xs : list nat) : list nat :=
  let sts := istarts (S (length body)) body O in
  nodup Nat.eq_dec
    (flat_map (fun i =>
                 match nth_error E i with
                 | Some n => aallowed W alloc inc body sts calls n
                 | None => []
                 end) xs).

(* The refusal: the acquires `xs` need different calls, and may take fewer
   calls than they are. *)
Definition acquire_none (W : nat) (alloc inc : Z) (body : list Z) (E : list Z)
                        (ps : list (nat * nat)) (xs : list nat) : bool :=
  match inc_calls (S (length body)) inc body O with
  | Some calls =>
      alone ps xs
      && forallb (fun i => (i <? length E)%nat) xs
      && (length (aallowed_all W alloc inc body calls E xs) <? length xs)%nat
  | None => false
  end.

Lemma acerts_nth : forall W alloc inc body calls E xs i n,
  acerts_ok W alloc inc body calls E xs = true ->
  nth_error E i = Some n ->
  exists x, nth_error xs i = Some x /\ acert_ok W alloc inc body calls n x = true.
Proof.
  intros W alloc inc body calls. induction E as [|n0 r IH]; intros [|x s] i n H Hn;
    cbn [acerts_ok] in H; try discriminate H.
  - destruct i; discriminate Hn.
  - apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in *.
    + injection Hn as <-. exists x. split; [reflexivity | exact H1].
    + exact (IH s i n H2 Hn).
Qed.

Lemma shares_from_nth : forall body ps i c r j k d,
  shares_from body ps i c j r = true ->
  nth_error r k = Some d ->
  share_ok body ps i c (j + k) d = true.
Proof.
  intros body ps i c r. induction r as [|d0 r IH]; intros j k d H Hk.
  - destruct k; discriminate Hk.
  - cbn [shares_from] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct k as [|k]; cbn [nth_error] in Hk.
    + injection Hk as <-. replace (j + 0)%nat with j by lia. exact H1.
    + replace (j + S k)%nat with (S j + k)%nat by lia. exact (IH (S j) k d H2 Hk).
Qed.

Lemma shares_ok_nth : forall body ps cs k i j c d,
  shares_ok body ps k cs = true ->
  (i < j)%nat ->
  nth_error cs i = Some c ->
  nth_error cs j = Some d ->
  share_ok body ps (k + i) c (k + j) d = true.
Proof.
  intros body ps cs. induction cs as [|c0 r IH]; intros k i j c d H Hij Hi Hj.
  - destruct i; discriminate Hi.
  - cbn [shares_ok] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in Hi.
    + injection Hi as <-. destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      replace (k + 0)%nat with k by lia.
      replace (k + S j)%nat with (S k + j)%nat by lia.
      exact (shares_from_nth body ps k c0 r (S k) j d H1 Hj).
    + destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      replace (k + S i)%nat with (S k + i)%nat by lia.
      replace (k + S j)%nat with (S k + j)%nat by lia.
      apply (IH (S k) i j c d H2); [lia | exact Hi | exact Hj].
Qed.

(* The byte a certificate's last window ends at is the end of its call. *)
Lemma aplace_end : forall W alloc inc body calls n x p u,
  acert_ok W alloc inc body calls n x = true ->
  nth_error calls (acall x) = Some (p, u) ->
  (let '(_, a, len) := aplace calls x in (a + len)%nat) = (p + u)%nat.
Proof.
  intros W alloc inc body calls n x p u H Hc. unfold acert_ok in H. unfold aplace.
  destruct x as [h a c | l k np a n1 c f fb]; cbn [acall] in Hc; rewrite Hc in *.
  - apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [Hap _]. apply Nat.leb_le in Hap. lia.
  - apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [Hmp _]. apply Nat.leb_le in Hmp. lia.
Qed.

Theorem acquire_none_sound : forall W alloc inc body E ps xs,
  acquire_none W alloc inc body E ps xs = true ->
  forall cs, acquire_frame W alloc inc body E cs ps = false.
Proof.
  intros W alloc inc body E ps xs Hnone cs.
  destruct (acquire_frame W alloc inc body E cs ps) eqn:Hw; [exfalso | reflexivity].
  unfold acquire_frame in Hw. unfold acquire_none in Hnone.
  destruct (inc_calls (S (length body)) inc body O) as [calls|]; [| discriminate Hnone].
  apply andb_prop in Hw. destruct Hw as [Hok Hsh].
  apply andb_prop in Hnone. destruct Hnone as [Hnone Hn].
  apply andb_prop in Hnone. destruct Hnone as [Hal Hin].
  apply Nat.ltb_lt in Hn. rewrite forallb_forall in Hin.
  set (cf := fun i => match nth_error cs i with Some x => acall x | None => O end).
  (* every acquire of `xs` has its certificate, and that takes a call the acquire may take *)
  assert (HA : forall i, In i xs ->
                 exists n x p u,
                   nth_error E i = Some n /\ nth_error cs i = Some x
                   /\ acert_ok W alloc inc body calls n x = true
                   /\ nth_error calls (acall x) = Some (p, u)).
  { intros i Hi. specialize (Hin i Hi). apply Nat.ltb_lt in Hin.
    destruct (nth_error E i) as [n|] eqn:En; [| apply nth_error_None in En; lia].
    destruct (acerts_nth W alloc inc body calls E cs i n Hok En) as (x & Ex & Hx).
    assert (Hc : exists p u, nth_error calls (acall x) = Some (p, u)).
    { unfold acert_ok in Hx. destruct x as [h a c | l k np a n1 c f fb]; cbn [acall];
        destruct (nth_error calls c) as [[p u]|]; try discriminate Hx; exists p, u; reflexivity. }
    destruct Hc as (p & u & Hc).
    exists n, x, p, u. split; [reflexivity |]. split; [exact Ex |]. split; [exact Hx | exact Hc]. }
  (* no two acquires of `xs` take one call *)
  assert (HB : forall ys, incl ys xs -> alone ps ys = true -> NoDup (map cf ys)).
  { induction ys as [|i ys IH]; intros Hsub Hy; [constructor |].
    cbn [alone] in Hy. apply andb_prop in Hy. destruct Hy as [Hfar Hy].
    cbn [map]. constructor; [| apply IH; [intros z Hz; apply Hsub; right; exact Hz | exact Hy]].
    intro Hmem. apply in_map_iff in Hmem. destruct Hmem as (j & Hej & Hj).
    rewrite forallb_forall in Hfar. specialize (Hfar j Hj).
    apply andb_prop in Hfar. destruct Hfar as [Hij Hpair].
    apply Nat.ltb_lt in Hij. apply negb_true_iff in Hpair.
    destruct (HA i (Hsub i (or_introl eq_refl))) as (n & x & p & u & _ & Ex & Hx & Hc).
    destruct (HA j (Hsub j (or_intror Hj))) as (n' & y & q & v & _ & Ey & Hy' & Hd).
    unfold cf in Hej. rewrite Ex, Ey in Hej.
    pose proof (shares_ok_nth body ps (map (aplace calls) cs) O i j (aplace calls x) (aplace calls y)
                  Hsh Hij (map_nth_error (aplace calls) i cs Ex) (map_nth_error (aplace calls) j cs Ey)) as Hs.
    cbn [Nat.add] in Hs.
    pose proof (aplace_end W alloc inc body calls n x p u Hx Hc) as Ep.
    pose proof (aplace_end W alloc inc body calls n' y q v Hy' Hd) as Eq.
    rewrite Hej in Hd. rewrite Hd in Hc. injection Hc as <- <-.
    unfold share_ok in Hs.
    destruct (aplace calls x) as [[h1 a1] l1]. destruct (aplace calls y) as [[h2 a2] l2].
    rewrite Hpair in Hs. cbn [andb orb] in Hs.
    rewrite orb_false_r in Hs. apply negb_true_iff in Hs. apply Nat.eqb_neq in Hs.
    lia. }
  assert (Hincl : incl (map cf xs) (aallowed_all W alloc inc body calls E xs)).
  { intros c Hc. apply in_map_iff in Hc. destruct Hc as (i & Hci & Hi).
    destruct (HA i Hi) as (n & x & p & u & En & Ex & Hx & _).
    unfold aallowed_all. apply nodup_In. apply in_flat_map. exists i.
    split; [exact Hi |]. rewrite En. unfold cf in Hci. rewrite Ex in Hci. subst c.
    exact (aallowed_complete W alloc inc body calls n x Hx). }
  pose proof (NoDup_incl_length (HB xs (incl_refl xs) Hal) Hincl) as Hlen.
  rewrite length_map in Hlen. lia.
Qed.

Print Assumptions acquire_none_sound.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `local.get 3 ; call 10 ; local.get 3 ; drop ; end`, the record holding one
   acquire on local 3: its certificate, by the call's place in the kernel's
   list. *)
Example a_recorded_acquire_is_accepted :
  acquire_frame 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3 ]
    [ AOne (HLocal 3) 0%nat 0%nat ] [] = true.
Proof. vm_compute. reflexivity. Qed.

(* The same bytes handing the call local 4: no certificates exist. *)
Example an_acquire_on_another_local_has_no_certificate :
  acquire_none 64 7 10 [ 32; 4; 16; 10; 32; 3; 26; 11 ] [ 3 ] [] [ 0%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The healthy one has no such refusal. *)
Example a_recorded_acquire_is_not_refused :
  acquire_none 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3 ] [] [ 0%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The call dropped (`drop ; nop` in its place): the acquire may take no call. *)
Example a_dropped_acquire_has_no_certificate :
  acquire_none 64 7 10 [ 32; 3; 26; 1; 32; 3; 26; 11 ] [ 3 ] [] [ 0%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Two acquires on local 3 and one call: each may take it, both cannot. *)
Example two_acquires_and_one_call_have_no_certificate :
  acquire_none 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3; 3 ] [] [ 0%nat; 1%nat ] = true
  /\ acquire_none 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3; 3 ] [] [ 0%nat ] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* Listed as an alternative, the two are no such set (they may share a call
   when their windows come out of the two arms of one `if`). *)
Example an_alternative_is_not_refused_by_count :
  acquire_none 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3; 3 ] [ (0%nat, 1%nat) ] [ 0%nat; 1%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A certificate for one acquire of a record that holds two is not the
   frame's: every named acquire has its own. *)
Example every_named_acquire_needs_its_certificate :
  acquire_frame 64 7 10 [ 32; 3; 16; 10; 32; 3; 26; 11 ] [ 3; 3 ]
    [ AOne (HLocal 3) 0%nat 0%nat ] [] = false.
Proof. vm_compute. reflexivity. Qed.
