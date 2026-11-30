(* Almide trust spine — the two frames accepted under another reading of the
   body, said of an execution through the calls with no premise left.

   GuardReleaseFirst.v and GuardReleaseGlobal.v accept a frame under a
   reading of its body (a callee that hands back its first parameter read
   as leaving it; a global read as a local), and say what the certificates
   say of every run of the function's tree IN WHICH the calls answered as
   the reading has it (`answers`, `keeps`). GuardCalleeExec.v shows that an
   execution through the calls (`exec_r`) is such a run, given facts the
   kernel computes on the bodies of the module's functions
   (GuardFrameExec.v: `firsts_ok`, `closed_trees`).

   Here the two are put together:

     `release_first_exec`    a frame `release_frame_first` accepts, whose
                             body is the one listed for function `f`, with
                             `firsts_ok` of the callees: in every execution
                             through the calls of `f`, what each certificate
                             says holds, and two calls that share an event
                             are apart.

     `release_global_exec`   the same for `release_frame_global`, with
                             `closed_trees` and no call of `f` that may
                             assign the global.

   What it does NOT say. `exec_r` is GuardCalleeExec.v's own account of a
   call: that a module's execution is one is not proved. That `fns` are the
   bodies the module has under those indices is not said here (the frame's
   body is tied to `f` by `tree_at fns f`, which reads the list it is
   given). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardThrough
  GuardApart GuardReleaseTree GuardOwnTree GuardReleaseTreeNone GuardCalleeFirst GuardReturnsFirst
  GuardReleaseFirst GuardGlobalLocal GuardReleaseGlobal GuardCalleeExec GuardFrameExec.
Import ListNotations.
Open Scope Z_scope.

Lemma exec_r_run : forall uo bo trees tbl d f Or fuel s tr o tree,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  trees f = Some tree ->
  run uo bo Or fuel tree s = (tr, o).
Proof.
  intros uo bo trees tbl d f Or fuel s tr o tree H Ht.
  destruct d as [|d]; [contradiction |]. cbn [exec_r] in H.
  destruct H as (tree0 & Ht0 & Hr & _). rewrite Ht in Ht0. injection Ht0 as <-. exact Hr.
Qed.

Section ReleaseExec.

Variable types imps funcs : list Z.
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable fns : list (Z * list Z).
Variable tbl : list Z.
Variable f : Z.

(* What a certificate says, in every execution through the calls of `f`.
   `hof`: the holder as the record names it (`hback` for a global read as a
   local). *)
Definition says_exec (hof : rholder -> rholder) (mvs : list (option (nat * nat)))
                     (evs : list (option Z)) (call : nat * nat * Z) (c : rcert) : Prop :=
  let '(p, used, r) := call in
  match c with
  | RFree e => nth_error evs e = Some None
  | RNamed e h a =>
      exists n,
        nth_error evs e = Some (Some n)
        /\ names (hof h) n = true
        /\ forall d Or fuel s tr o,
             exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest, cstk x = v :: rest /\ handed_in (hof h) x v
  | RMoved e =>
      exists n a b,
        nth_error evs e = Some (Some n)
        /\ nth_error mvs e = Some (Some (a, b))
        /\ 0 <= n < 2684354560
        /\ (a <= p <= b)%nat
        /\ forall d Or fuel s tr o,
             exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest sa,
               cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n
  end.

Theorem release_first_exec : forall D mvs W types1 funcs1 alloc rels body evs cs callees,
  release_frame_first D mvs W types imps funcs types1 funcs1 alloc rels body evs cs callees ->
  firsts_ok types imps funcs D fns = true ->
  tree_at types imps funcs fns f = Some (tree_or_nil types imps funcs body) ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall i call c,
          nth_error calls i = Some call -> nth_error cs i = Some c ->
          says_exec (fun h => h) mvs evs call c)
    /\ forall i j p u r c q u' r' d0,
         (i < j)%nat ->
         nth_error (combine calls cs) i = Some ((p, u, r), c) ->
         nth_error (combine calls cs) j = Some ((q, u', r'), d0) ->
         ev_of d0 = ev_of c ->
         exists w L,
           apart_l (tfuel (tfirst D tree)) (tfirst D tree) p q = Some (w, L)
           /\ forall d Or fuel s tr o,
                exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
                forall t1 e1 x t2 e2 y t3,
                  tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                  (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                  exists h z, In h L /\ In (h, z) t2.
Proof.
  intros D mvs W types1 funcs1 alloc rels body evs cs callees Hf Hok Hbody.
  destruct (release_first_sound D mvs W types imps funcs types1 funcs1 alloc rels body evs cs callees Hf)
    as (tree & calls & Ht & Hcalls & Hlen & Hsays & Hshare & _).
  unfold tree_or_nil in Hbody. rewrite Ht in Hbody.
  assert (Hrun : forall d Or fuel s tr o,
            exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
            run uo bo Or fuel tree s = (tr, o) /\ answers Or (dcalls D tree) tr).
  { intros d Or fuel s tr o E. split.
    - exact (exec_r_run uo bo _ tbl d f Or fuel s tr o tree E Hbody).
    - exact (exec_r_answers uo bo _ tbl D d f Or fuel s tr o tree E Hbody
               (firsts_ok_sound types imps funcs D fns Hok)). }
  exists tree, calls. split; [exact Ht |]. split; [exact Hcalls |]. split; [exact Hlen |]. split.
  - intros i [[p used] r] c Hi Hc. pose proof (Hsays i _ c Hi Hc) as H.
    destruct c as [e h a | e | e]; cbn [says_first says_exec] in H |- *.
    + destruct H as (n & Hn & Hnm & Hr). exists n. split; [exact Hn |]. split; [exact Hnm |].
      intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
      exact (Hr uo bo Or fuel s tr o R A).
    + exact H.
    + destruct H as (n & a & b & Hn & Hm & Hrange & Hin & Hr). exists n, a, b.
      split; [exact Hn |]. split; [exact Hm |]. split; [exact Hrange |]. split; [exact Hin |].
      intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
      exact (Hr uo bo Or fuel s tr o R A).
  - intros i j p u r c q u' r' d0 Hij Hi Hj He.
    destruct (Hshare i j p u r c q u' r' d0 Hij Hi Hj He) as (w & L & Ha & Hr).
    exists w, L. split; [exact Ha |].
    intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
    exact (Hr uo bo Or fuel s tr o R A).
Qed.

Theorem release_global_exec : forall g L reb ind mvs W alloc rels body body1 evs cs,
  release_frame_global g L mvs W types imps funcs alloc rels body body1 evs cs ->
  closed_trees types imps funcs g reb ind tbl fns = true ->
  tree_at types imps funcs fns f = Some (tree_or_nil types imps funcs body) ->
  no_rebind_call reb ind (tree_or_nil types imps funcs body) = true ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall i call c,
          nth_error calls i = Some call -> nth_error cs i = Some c ->
          says_exec (hback g L) mvs evs call c)
    /\ forall i j p u r c q u' r' d0,
         (i < j)%nat ->
         nth_error (combine calls cs) i = Some ((p, u, r), c) ->
         nth_error (combine calls cs) j = Some ((q, u', r'), d0) ->
         ev_of d0 = ev_of c ->
         exists w Ls,
           apart_l (tfuel (tglob g L tree)) (tglob g L tree) p q = Some (w, Ls)
           /\ forall d Or fuel s tr o,
                exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
                forall t1 e1 x t2 e2 y t3,
                  tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                  (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                  exists h z, In h Ls /\ In (h, z) t2.
Proof.
  intros g L reb ind mvs W alloc rels body body1 evs cs Hf Hc Hat Hq.
  destruct (release_global_sound g L mvs W types imps funcs alloc rels body body1 evs cs Hf)
    as (tree & calls & Ht & Hcalls & Hlen & Hsays & Hshare).
  unfold tree_or_nil in Hat, Hq. rewrite Ht in Hat, Hq.
  assert (Hrun : forall d Or fuel s tr o,
            exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
            run uo bo Or fuel tree s = (tr, o) /\ keeps Or g (cposs tree) tr).
  { intros d Or fuel s tr o E. split.
    - exact (exec_r_run uo bo _ tbl d f Or fuel s tr o tree E Hat).
    - exact (exec_r_keeps uo bo _ tbl g reb ind
               (closed_trees_fns types imps funcs g reb ind tbl fns Hc)
               (closed_trees_tbl types imps funcs g reb ind tbl fns Hc)
               d f Or fuel s tr o tree E Hat Hq). }
  exists tree, calls. split; [exact Ht |]. split; [exact Hcalls |]. split; [exact Hlen |]. split.
  - intros i [[p used] r] c Hi Hcc. pose proof (Hsays i _ c Hi Hcc) as H.
    destruct c as [e h a | e | e]; cbn [says_global says_exec] in H |- *.
    + destruct H as (n & Hn & Hnm & Hr). exists n. split; [exact Hn |]. split; [exact Hnm |].
      intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
      exact (Hr uo bo Or fuel s tr o R A).
    + exact H.
    + destruct H as (n & a & b & Hn & Hm & Hrange & Hin & Hr). exists n, a, b.
      split; [exact Hn |]. split; [exact Hm |]. split; [exact Hrange |]. split; [exact Hin |].
      intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
      exact (Hr uo bo Or fuel s tr o R A).
  - intros i j p u r c q u' r' d0 Hij Hi Hj He.
    destruct (Hshare i j p u r c q u' r' d0 Hij Hi Hj He) as (w & Ls & Ha & Hr).
    exists w, Ls. split; [exact Ha |].
    intros d Or fuel s tr o E. destruct (Hrun d Or fuel s tr o E) as [R A].
    exact (Hr uo bo Or fuel s tr o R A).
Qed.

End ReleaseExec.

Print Assumptions release_first_exec.
Print Assumptions release_global_exec.
