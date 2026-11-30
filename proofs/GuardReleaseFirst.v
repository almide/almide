(* Almide trust spine — the release rule on a frame whose callees hand back
   their first operand.

   A frame that passes a block to a function and releases what the function
   returned is refused by the release rule: to the rule the call's result is
   an unknown value, and the record names the local the block was passed
   from. When the function called does nothing but return its first
   parameter, the frame is healthy and the refusal is the rule's shortfall.

   Here the rule is asked with such calls read as taking one operand less
   and leaving nothing (GuardCalleeFirst.v's `tfirst`):

     `release_frame_first`  the kernel read a tree for the body from the
                            module's own signatures; the tree it reads from
                            signatures in which every function of `D` takes
                            one operand less and leaves nothing is that tree
                            rewritten (`tfirst D`); the frozen rule and the
                            rule that reads the tree alone accept the frame
                            under those signatures; and each function of `D`
                            the kernel was handed the body of has a tree
                            GuardReturnsFirst.v's `returns_first_ok` accepts.

     `release_first_sound`  then what each certificate says of its call
                            holds in every run of the body's tree IN WHICH
                            each call of a function in `D` came with its
                            operands and was answered with the first of them
                            (`says_first`), and two calls that share an
                            event are apart in those runs; and every run of
                            each callee's tree that ends leaves, on top of
                            its stack, what its local 0 held at the start.

   What it does NOT say. The two halves are not joined: the caller's is
   under a premise about the oracle's answers, the callee's is about the
   callee's own runs, and nothing here says the oracle's answer at a call is
   the result of a run of the callee (GuardCompose.v's `exec` hands back
   memory alone). `callees` pairs a function's index with a body; that the
   body is the one the module has at that index is not asked here (the
   statement closed over a module's bytes is not in this file), nor that
   every function of `D` the frame calls is among them. What the rule
   itself does not say (names not values, GuardReleaseTree.v's header) is
   unchanged. The reference run is this development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardThrough
  GuardApart GuardReleaseTree GuardOwnTree GuardReleaseTreeNone GuardCalleeFirst GuardReturnsFirst.
Import ListNotations.
Open Scope Z_scope.

(* What a certificate says of its call, in every run of the tree in which
   the calls of the functions in `D` were answered with their first
   operand. *)
Definition says_first (D : list Z) (mvs : list (option (nat * nat))) (tree : list node)
                      (evs : list (option Z)) (call : nat * nat * Z) (c : rcert) : Prop :=
  let '(p, used, r) := call in
  match c with
  | RFree e => nth_error evs e = Some None
  | RNamed e h a =>
      exists n,
        nth_error evs e = Some (Some n)
        /\ names h n = true
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             answers Or (dcalls D tree) tr ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest, cstk x = v :: rest /\ handed_in h x v
  | RMoved e =>
      exists n a b,
        nth_error evs e = Some (Some n)
        /\ nth_error mvs e = Some (Some (a, b))
        /\ 0 <= n < 2684354560
        /\ (a <= p <= b)%nat
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             answers Or (dcalls D tree) tr ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest sa,
               cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n
  end.

Lemma says_first_of : forall D mvs tree evs call c,
  says_tree mvs (tfirst D tree) evs call c -> says_first D mvs tree evs call c.
Proof.
  intros D mvs tree evs [[p used] r] c H. destruct c as [e h a | e | e]; cbn [says_tree says_first] in *.
  - destruct H as (n & Hn & Hnm & Hrun). exists n. split; [exact Hn |]. split; [exact Hnm |].
    intros uo bo Or fuel s tr o Hr Ha.
    exact (Hrun uo bo Or fuel s tr o (first_same uo bo Or D fuel tree s tr o Hr Ha)).
  - exact H.
  - destruct H as (n & a & b & Hn & Hm & Hrange & Hin & Hrun). exists n, a, b.
    split; [exact Hn |]. split; [exact Hm |]. split; [exact Hrange |]. split; [exact Hin |].
    intros uo bo Or fuel s tr o Hr Ha.
    exact (Hrun uo bo Or fuel s tr o (first_same uo bo Or D fuel tree s tr o Hr Ha)).
Qed.

(* `callees`: a function of `D` and the body the kernel was handed for it. *)
Definition release_frame_first (D : list Z) (mvs : list (option (nat * nat))) (W : nat)
                               (types imps funcs types1 funcs1 : list Z) (alloc : Z)
                               (rels : list Z) (body : list Z) (evs : list (option Z))
                               (cs : list rcert) (callees : list (Z * list Z)) : Prop :=
  tree_read types imps funcs body = true
  /\ tree_or_nil types1 imps funcs1 body = tfirst D (tree_or_nil types imps funcs body)
  /\ release_frame_t mvs W types1 imps funcs1 alloc rels body evs cs = true
  /\ release_tree_frame mvs W types1 imps funcs1 alloc rels body evs cs = true
  /\ forallb (fun c => existsb (Z.eqb (fst c)) D
                       && returns_first_ok (tree_or_nil types imps funcs (snd c))) callees = true.

Theorem release_first_sound : forall D mvs W types imps funcs types1 funcs1 alloc rels body evs cs callees,
  release_frame_first D mvs W types imps funcs types1 funcs1 alloc rels body evs cs callees ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall i call c,
          nth_error calls i = Some call -> nth_error cs i = Some c -> says_first D mvs tree evs call c)
    /\ (forall i j p u r c q u' r' d,
          (i < j)%nat ->
          nth_error (combine calls cs) i = Some ((p, u, r), c) ->
          nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
          ev_of d = ev_of c ->
          exists w L,
            apart_l (tfuel (tfirst D tree)) (tfirst D tree) p q = Some (w, L)
            /\ forall uo bo Or fuel s tr o,
                 run uo bo Or fuel tree s = (tr, o) ->
                 answers Or (dcalls D tree) tr ->
                 forall t1 e1 x t2 e2 y t3,
                   tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                   (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                   exists h z, In h L /\ In (h, z) t2)
    /\ forall g gbody, In (g, gbody) callees ->
         In g D
         /\ forall uo bo Or fuel s tr o sf,
              run uo bo Or fuel (tree_or_nil types imps funcs gbody) s = (tr, o) ->
              outst o sf ->
              exists rest, cstk sf = cloc s 0 :: rest.
Proof.
  intros D mvs W types imps funcs types1 funcs1 alloc rels body evs cs callees (Hread & Hsame & _ & Htree & Hcal).
  destruct (release_tree_frame_sound mvs W types1 imps funcs1 alloc rels body evs cs Htree)
    as (tree1 & calls & Ht1 & Hcalls & Hlen & Hsays & Hshare).
  assert (E1 : tree1 = tfirst D (tree_or_nil types imps funcs body)).
  { rewrite <- Hsame. unfold tree_or_nil. rewrite Ht1. reflexivity. }
  subst tree1.
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hread) |].
  split; [exact Hcalls |]. split; [exact Hlen |]. split.
  - intros i call c Hi Hc. exact (says_first_of D mvs _ evs call c (Hsays i call c Hi Hc)).
  - split.
    + intros i j p u r c q u' r' d Hij Hi Hj He.
      destruct (Hshare i j p u r c q u' r' d Hij Hi Hj He) as (w & L & Ha & Hrun).
      exists w, L. split; [exact Ha |].
      intros uo bo Or fuel s tr o Hr Hans.
      exact (Hrun uo bo Or fuel s tr o (first_same uo bo Or D fuel _ s tr o Hr Hans)).
    + intros g gbody Hin. rewrite forallb_forall in Hcal. specialize (Hcal (g, gbody) Hin).
      cbn [fst snd] in Hcal. apply andb_prop in Hcal. destruct Hcal as [Hd Hok]. split.
      * apply existsb_exists in Hd. destruct Hd as (x & Hx & Hxe). apply Z.eqb_eq in Hxe. subst x. exact Hx.
      * intros uo bo Or fuel s tr o sf Hr Ho.
        exact (returns_first uo bo Or fuel _ s tr o sf Hok Hr Ho).
Qed.

Print Assumptions release_first_sound.
