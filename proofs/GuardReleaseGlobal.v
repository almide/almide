(* Almide trust spine — the release rule on a frame that releases what a
   global held before its calls.

   A frame that reads a global into a local, calls other functions, and then
   releases the local is recorded as a release of "what the global holds".
   The release rule refuses it: to the rule every call forgets every global,
   so the local is not seen to hold what the global holds at the release.
   When no function called assigns the global, the frame is healthy and the
   refusal is the rule's shortfall.

   Here the rule is asked with the global read as a local no instruction of
   the body names (GuardGlobalLocal.v's `tglob`), and the record's name of
   the global as that local:

     `release_frame_global`  the kernel read a tree for the body; the tree
                             of the rewritten body is that tree rewritten
                             (`tglob g L`); no instruction of the body's
                             tree names local `L`; the record names `L`
                             nowhere, gives the global's event no stretch,
                             and no certificate reads a word of a block `L`
                             holds (`global_ok`); the two bodies have the
                             same release calls; and the frozen rule and the
                             rule that reads the tree alone accept the
                             rewritten frame.

     `release_global_sound`  then what each certificate says of its call
                             holds in every run of the body's tree IN WHICH
                             every call left global `g` as it found it
                             (`says_global`: a certificate that names local
                             `L` says the call is handed what GLOBAL `g`
                             holds in the state the run is in), and two
                             calls that share an event are apart in those
                             runs.

   What it does NOT say. `keeps` is a PREMISE about the run of the caller:
   the oracle's answer at each call leaves global `g` as the call found it.
   Which functions may assign the global is GuardView.v's list (a
   computation against every body, with no theorem about runs); nothing here
   reads it, and nothing ties the oracle's answer to a run of the function
   called. What the rule itself does not say (names not values,
   GuardReleaseTree.v's header) is unchanged. The reference run is this
   development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardThrough
  GuardApart GuardReleaseTree GuardOwnTree GuardReleaseTreeNone GuardGlobalLocal.
Import ListNotations.
Open Scope Z_scope.

(* The record's name of global `g`. *)
Definition gname (g : Z) : Z := 3221225472 + g.

Definition ren_ev (g L : Z) (e : option Z) : option Z :=
  match e with
  | Some n => if n =? gname g then Some L else Some n
  | None => None
  end.

Definition ren_evs (g L : Z) (evs : list (option Z)) : list (option Z) := map (ren_ev g L) evs.

(* The holder a certificate of the rewritten frame stands for in the frame
   as it is. *)
Definition hback (g L : Z) (h : rholder) : rholder :=
  match h with
  | RLocal l => if l =? L then RGlobal g else h
  | _ => h
  end.

Definition global_ok (g L : Z) (mvs : list (option (nat * nat))) (evs : list (option Z))
                     (cs : list rcert) : bool :=
  (0 <=? L) && (L <? 2684354560) && (0 <=? g) && (g <? 1073741824)
  && forallb (fun e => match e with Some n => negb (n =? L) | None => true end) evs
  && forallb (fun em => match em with (Some n, Some _) => negb (n =? gname g) | _ => true end) (combine evs mvs)
  && forallb (fun c => match c with RNamed _ (RWord l _) _ => negb (l =? L) | _ => true end) cs.

(* What a certificate of the rewritten frame says of its call, in every run
   of the tree in which every call left global `g` as it found it. *)
Definition says_global (g L : Z) (mvs : list (option (nat * nat))) (tree : list node)
                       (evs : list (option Z)) (call : nat * nat * Z) (c : rcert) : Prop :=
  let '(p, used, r) := call in
  match c with
  | RFree e => nth_error evs e = Some None
  | RNamed e h a =>
      exists n,
        nth_error evs e = Some (Some n)
        /\ names (hback g L h) n = true
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             keeps Or g (cposs tree) tr ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest, cstk x = v :: rest /\ handed_in (hback g L h) x v
  | RMoved e =>
      exists n a b,
        nth_error evs e = Some (Some n)
        /\ nth_error mvs e = Some (Some (a, b))
        /\ 0 <= n < 2684354560
        /\ (a <= p <= b)%nat
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             keeps Or g (cposs tree) tr ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest sa,
               cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n
  end.

Lemma nth_error_combine : forall (A B : Type) (l1 : list A) (l2 : list B) n a b,
  nth_error l1 n = Some a -> nth_error l2 n = Some b -> nth_error (combine l1 l2) n = Some (a, b).
Proof.
  intros A B l1. induction l1 as [|x l1 IH]; intros l2 n a b H1 H2.
  - destruct n; discriminate H1.
  - destruct l2 as [|y l2]; [destruct n; discriminate H2 |].
    destruct n as [|n]; cbn [nth_error combine] in *.
    + injection H1 as <-. injection H2 as <-. reflexivity.
    + exact (IH l2 n a b H1 H2).
Qed.

(* The event the record has where the renamed record has `Some n`. *)
Lemma ren_at : forall g L evs e n,
  nth_error (ren_evs g L evs) e = Some (Some n) ->
  (nth_error evs e = Some (Some (gname g)) /\ n = L)
  \/ (nth_error evs e = Some (Some n) /\ n <> gname g).
Proof.
  intros g L evs e n H. unfold ren_evs in H. rewrite nth_error_map in H.
  destruct (nth_error evs e) as [[n0|]|]; cbn [option_map ren_ev] in H; try discriminate H.
  destruct (n0 =? gname g) eqn:E.
  - apply Z.eqb_eq in E. subst n0. injection H as <-. left. split; reflexivity.
  - apply Z.eqb_neq in E. injection H as <-. right. split; [reflexivity | exact E].
Qed.

Lemma says_global_of : forall g L mvs tree evs cs call c,
  global_ok g L mvs evs cs = true ->
  In c cs ->
  fresh L tree = true ->
  says_tree mvs (tglob g L tree) (ren_evs g L evs) call c ->
  says_global g L mvs tree evs call c.
Proof.
  intros g L mvs tree evs cs [[p used] r] c Hok Hin Hfresh H.
  unfold global_ok in Hok.
  apply andb_prop in Hok. destruct Hok as [Hok Hcs].
  apply andb_prop in Hok. destruct Hok as [Hok Hmv].
  apply andb_prop in Hok. destruct Hok as [Hok Hev].
  apply andb_prop in Hok. destruct Hok as [Hok Hg2].
  apply andb_prop in Hok. destruct Hok as [Hok Hg1].
  apply andb_prop in Hok. destruct Hok as [HL1 HL2].
  apply Z.leb_le in HL1. apply Z.ltb_lt in HL2. apply Z.leb_le in Hg1. apply Z.ltb_lt in Hg2.
  rewrite forallb_forall in Hev, Hmv, Hcs.
  (* a name the record has that is not the global's is not `L` *)
  assert (HnotL : forall e n, nth_error evs e = Some (Some n) -> n <> L).
  { intros e n He. specialize (Hev (Some n) (nth_error_In _ _ He)). cbn in Hev.
    apply negb_true_iff in Hev. apply Z.eqb_neq in Hev. exact Hev. }
  (* the run of the rewritten tree beside a run of the tree *)
  assert (Hside : forall uo bo Or fuel s tr o,
            run uo bo Or fuel tree s = (tr, o) -> keeps Or g (cposs tree) tr ->
            exists tr' o', run uo bo Or fuel (tglob g L tree) (with_local g L s) = (tr', o') /\ trel g L tr tr').
  { intros uo bo Or fuel s tr o Hr Hk.
    destruct (global_local_run uo bo Or g L fuel tree s (with_local g L s) tr o Hr (rel_with_local g L s) Hfresh Hk)
      as (tr' & o' & Hr' & Ht & _).
    exists tr', o'. split; assumption. }
  destruct c as [e h a | e | e]; cbn [says_tree says_global] in *.
  - (* a named event *)
    destruct H as (n & Hn & Hnm & Hrun).
    destruct (ren_at g L evs e n Hn) as [[He ->] | [He Hne]].
    + (* the global's event: the certificate names `L` *)
      destruct h as [l | l off | g']; cbn [names] in Hnm.
      * apply andb_prop in Hnm. destruct Hnm as [Hl _]. apply Z.eqb_eq in Hl. subst l.
        exists (gname g). split; [exact He |].
        cbn [hback]. rewrite Z.eqb_refl. split.
        { cbn [names]. unfold gname. rewrite Z.eqb_refl.
          apply Z.leb_le in Hg1. apply Z.ltb_lt in Hg2. rewrite Hg1, Hg2. reflexivity. }
        intros uo bo Or fuel s tr o Hr Hk x Hx Hlen.
        destruct (Hside uo bo Or fuel s tr o Hr Hk) as (tr' & o' & Hr' & Ht).
        destruct (trel_in g L tr tr' p x Ht Hx) as (x' & Hx' & (Hk' & _ & _ & _ & HLx & _)).
        destruct (Hrun uo bo Or fuel _ tr' o' Hr' x' Hx' ltac:(rewrite Hk'; exact Hlen)) as (v & rest & Hs & Hh).
        exists v, rest. split; [rewrite <- Hk'; exact Hs |].
        cbn [handed_in] in *. rewrite Hh. exact HLx.
      * exfalso. apply orb_prop in Hnm. destruct Hnm as [Hnm | Hnm].
        -- apply andb_prop in Hnm. destruct Hnm as [Hnm _]. apply andb_prop in Hnm. destruct Hnm as [Hl _].
           apply Z.eqb_eq in Hl. subst l.
           specialize (Hcs _ Hin). cbn in Hcs. rewrite Z.eqb_refl in Hcs. discriminate Hcs.
        -- apply andb_prop in Hnm. destruct Hnm as [Hnm _]. apply andb_prop in Hnm. destruct Hnm as [Hnm _].
           apply andb_prop in Hnm. destruct Hnm as [Hl H0]. apply Z.eqb_eq in Hl. apply Z.leb_le in H0. lia.
      * exfalso. apply andb_prop in Hnm. destruct Hnm as [Hnm _]. apply andb_prop in Hnm. destruct Hnm as [Hl H0].
        apply Z.eqb_eq in Hl. apply Z.leb_le in H0. lia.
    + (* another event *)
      pose proof (HnotL e n He) as HnL.
      assert (Hback : hback g L h = h).
      { destruct h as [l | l off | g']; cbn [hback]; try reflexivity.
        cbn [names] in Hnm. apply andb_prop in Hnm. destruct Hnm as [Hl _]. apply Z.eqb_eq in Hl. subst l.
        apply Z.eqb_neq in HnL. rewrite HnL. reflexivity. }
      exists n. split; [exact He |]. rewrite Hback. split; [exact Hnm |].
      intros uo bo Or fuel s tr o Hr Hk x Hx Hlen.
      destruct (Hside uo bo Or fuel s tr o Hr Hk) as (tr' & o' & Hr' & Ht).
      destruct (trel_in g L tr tr' p x Ht Hx) as (x' & Hx' & (Hk' & Hm' & _ & Hl' & _ & Hg')).
      destruct (Hrun uo bo Or fuel _ tr' o' Hr' x' Hx' ltac:(rewrite Hk'; exact Hlen)) as (v & rest & Hs & Hh).
      exists v, rest. split; [rewrite <- Hk'; exact Hs |].
      destruct h as [l | l off | g']; cbn [handed_in names] in *.
      * apply andb_prop in Hnm. destruct Hnm as [Hl _]. apply Z.eqb_eq in Hl. subst l.
        rewrite Hh. exact (Hl' n HnL).
      * assert (HlL : l <> L).
        { specialize (Hcs _ Hin). cbn in Hcs. apply negb_true_iff in Hcs. apply Z.eqb_neq in Hcs. exact Hcs. }
        rewrite Hh, Hm', (Hl' l HlL). reflexivity.
      * assert (Hgg : g' <> g).
        { apply andb_prop in Hnm. destruct Hnm as [Hnm _]. apply andb_prop in Hnm. destruct Hnm as [Hl _].
          apply Z.eqb_eq in Hl. unfold gname in Hne. lia. }
        rewrite Hh. exact (Hg' g' Hgg).
  - (* an event that names nothing *)
    unfold ren_evs in H. rewrite nth_error_map in H.
    destruct (nth_error evs e) as [[n0|]|]; cbn [option_map ren_ev] in H; try discriminate H; [| reflexivity].
    destruct (n0 =? gname g); discriminate H.
  - (* a moved credit *)
    destruct H as (n & a & b & Hn & Hmvs & Hrange & Hab & Hrun).
    destruct (ren_at g L evs e n Hn) as [[He ->] | [He Hne]].
    + exfalso. specialize (Hmv _ (nth_error_In _ _ (nth_error_combine _ _ evs mvs e _ _ He Hmvs))).
      cbv beta iota in Hmv. rewrite Z.eqb_refl in Hmv. discriminate Hmv.
    + pose proof (HnotL e n He) as HnL.
      exists n, a, b. split; [exact He |]. split; [exact Hmvs |]. split; [exact Hrange |]. split; [exact Hab |].
      intros uo bo Or fuel s tr o Hr Hk x Hx Hlen.
      destruct (Hside uo bo Or fuel s tr o Hr Hk) as (tr' & o' & Hr' & Ht).
      destruct (trel_in g L tr tr' p x Ht Hx) as (x' & Hx' & (Hk' & _ & He' & _)).
      destruct (Hrun uo bo Or fuel _ tr' o' Hr' x' Hx' ltac:(rewrite Hk'; exact Hlen))
        as (v & rest & sa' & Hs & Hsa & Hcev & Hv).
      destruct (trel_in_inv g L tr tr' a sa' Ht Hsa) as (sa & Hsa0 & (_ & _ & Hes & Hls & _)).
      exists v, rest, sa. split; [rewrite <- Hk'; exact Hs |]. split; [exact Hsa0 |].
      split; [rewrite <- Hes, <- He'; exact Hcev |]. rewrite Hv. exact (Hls n HnL).
Qed.

Definition release_frame_global (g L : Z) (mvs : list (option (nat * nat))) (W : nat)
                                (types imps funcs : list Z) (alloc : Z) (rels : list Z)
                                (body body1 : list Z) (evs : list (option Z)) (cs : list rcert) : Prop :=
  tree_read types imps funcs body = true
  /\ tree_or_nil types imps funcs body1 = tglob g L (tree_or_nil types imps funcs body)
  /\ fresh L (tree_or_nil types imps funcs body) = true
  /\ global_ok g L mvs evs cs = true
  /\ rel_calls (S (length body1)) rels body1 O false [] = rel_calls (S (length body)) rels body O false []
  /\ release_frame_t mvs W types imps funcs alloc rels body1 (ren_evs g L evs) cs = true
  /\ release_tree_frame mvs W types imps funcs alloc rels body1 (ren_evs g L evs) cs = true.

Theorem release_global_sound : forall g L mvs W types imps funcs alloc rels body body1 evs cs,
  release_frame_global g L mvs W types imps funcs alloc rels body body1 evs cs ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall i call c,
          nth_error calls i = Some call -> nth_error cs i = Some c -> says_global g L mvs tree evs call c)
    /\ forall i j p u r c q u' r' d,
         (i < j)%nat ->
         nth_error (combine calls cs) i = Some ((p, u, r), c) ->
         nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
         ev_of d = ev_of c ->
         exists w Ls,
           apart_l (tfuel (tglob g L tree)) (tglob g L tree) p q = Some (w, Ls)
           /\ forall uo bo Or fuel s tr o,
                run uo bo Or fuel tree s = (tr, o) ->
                keeps Or g (cposs tree) tr ->
                forall t1 e1 x t2 e2 y t3,
                  tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                  (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                  exists h z, In h Ls /\ In (h, z) t2.
Proof.
  intros g L mvs W types imps funcs alloc rels body body1 evs cs
         (Hread & Hsame & Hfresh & Hok & Hcalls0 & _ & Htree).
  destruct (release_tree_frame_sound mvs W types imps funcs alloc rels body1 (ren_evs g L evs) cs Htree)
    as (tree1 & calls & Ht1 & Hcalls & Hlen & Hsays & Hshare).
  assert (E1 : tree1 = tglob g L (tree_or_nil types imps funcs body)).
  { rewrite <- Hsame. unfold tree_or_nil. rewrite Ht1. reflexivity. }
  subst tree1.
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hread) |].
  split; [rewrite <- Hcalls0; exact Hcalls |]. split; [exact Hlen |]. split.
  - intros i call c Hi Hc.
    exact (says_global_of g L mvs _ evs cs call c Hok (nth_error_In _ _ Hc) Hfresh (Hsays i call c Hi Hc)).
  - intros i j p u r c q u' r' d Hij Hi Hj He.
    destruct (Hshare i j p u r c q u' r' d Hij Hi Hj He) as (w & Ls & Ha & Hrun).
    exists w, Ls. split; [exact Ha |].
    intros uo bo Or fuel s tr o Hr Hk t1 e1 x t2 e2 y t3 Htr Hpq.
    destruct (global_local_run uo bo Or g L fuel _ s (with_local g L s) tr o Hr (rel_with_local g L s) Hfresh Hk)
      as (tr' & o' & Hr' & Ht & _).
    subst tr. unfold trel in Ht.
    apply Forall2_app_inv_l in Ht. destruct Ht as (t1' & r1 & _ & Hr1 & ->).
    inversion Hr1 as [| e1x [e1' x'] rest1 r2 [Hfst1 _] Hr2]; subst. cbn [fst] in Hfst1. subst e1'.
    apply Forall2_app_inv_l in Hr2. destruct Hr2 as (t2' & r3 & Ht2 & Hr3 & ->).
    inversion Hr3 as [| e2y [e2' y'] rest3 t3' [Hfst2 _] _]; subst. cbn [fst] in Hfst2. subst e2'.
    destruct (Hrun uo bo Or fuel _ _ o' Hr' t1' e1 x' t2' e2 y' t3' eq_refl Hpq) as (h & z' & Hh & Hz).
    destruct (trel_in_inv g L t2 t2' h z' Ht2 Hz) as (z & Hz0 & _).
    exists h, z. split; assumption.
Qed.

Print Assumptions release_global_sound.
