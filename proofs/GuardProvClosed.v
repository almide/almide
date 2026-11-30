(* Almide trust spine — GuardProv.v's statement, about the trees the kernel
   reads from a module's own bytes.

   GuardProv.v's `prov_frame_exec` is about a list of bodies it is handed.
   Here the functions accounted for are the ones GuardFunction.v's
   `module_tree` reads from the module: its type, import and function
   sections and the body the code section has under the index.

     `tsums_ok` / `tprov_ok`   GuardProv.v's two computations, over any
                               table of trees.
     `prov_trees_exec`         its theorem, over any table of trees.
     `prov_module_exec`        with the table `module_tree wasm`: at every
                               listed byte of function `f` a load or a store
                               starts that reaches no further past its
                               address than each named source allows
                               (GuardProv.v's `reach_of`), and in every
                               execution through the calls of the module's
                               functions, every time the run stands there,
                               the address is one of the named sources: what
                               that local held when `f` was entered, what a
                               call of function `alloc` left in the
                               execution, or what a call of it with `n` on
                               top of its stack left in the execution.

     `module_prov`             ONE proposition per module: function `alloc`
                               of the module is the allocator and `hp` what
                               its frontier global starts as (GuardFunction.v's
                               `module_heap`), the module declares one memory
                               and imports none (`one_memory`: "the address"
                               of a load or a store is an address of it), and
                               the one computation (`all_ok`) accepted the
                               summaries and the lists.
     `module_prov_upto`        of a module so stated: the same conclusions about
                               a run of `f` that has COME TO a listed byte
                               (GuardProv.v's `exec_r_upto`: nothing is asked
                               of the call the run may stand in or of any later
                               one), the allocator's call having come BEFORE
                               (`alloc_before`).

   What it does NOT say. `prov_module_exec` and `prov_module_all` take the
   allocator's index and the heap's start as numbers in no hypothesis, speak of
   whole executions only, and find the allocator's call anywhere in the
   execution: `module_prov_upto` is the statement that has `module_heap` in its
   premise and its conclusion, and it is the one a module's file is counted by
   (scripts/probe-yardstick/prov_goals.py writes `stated : module_prov ...`).
   And what GuardProv.v's header lists (among it: that a block asked `n` bytes
   for has twelve and `n`, and that the block is still allocated at the
   access). A function `module_tree` reads no tree for is, to
   `exec_r`, a function not accounted for. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv.
Import ListNotations.
Open Scope Z_scope.

Section Trees.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable alloc : Z.
Variable K : nat.

Definition tsum_ok1 (Sm : list entry) (e : entry) : bool :=
  (0 <=? fst (fst e))
  && match trees (fst (fst e)) with
     | Some t =>
         match seqa (an1 alloc (sm_of Sm) K note_none) t (init (snd (fst e))) with
         | Some R => exit_ok (snd e) R
         | None => false
         end
     | None => false
     end.

Definition tsums_ok (Sm : list entry) : bool := forallb (tsum_ok1 Sm) Sm.

Lemma tsums_ok_sound : forall Sm,
  tsums_ok Sm = true ->
  forall x l, sm_of Sm x = Some l -> x <> alloc ->
  0 <= x
  /\ exists tree n R,
       trees x = Some tree
       /\ seqa (an1 alloc (sm_of Sm) K note_none) tree (init n) = Some R
       /\ exit_ok l R = true.
Proof.
  intros Sm H x l Hs _. destruct (sm_of_in Sm x l Hs) as (n & Hin).
  unfold tsums_ok in H. rewrite forallb_forall in H. specialize (H _ Hin).
  unfold tsum_ok1 in H. cbn [fst snd] in H.
  apply andb_prop in H. destruct H as [H0 H]. apply Z.leb_le in H0. split; [exact H0 |].
  destruct (trees x) as [t|]; [| discriminate H].
  destruct (seqa (an1 alloc (sm_of Sm) K note_none) t (init n)) as [R|] eqn:ER; [| discriminate H].
  exists t, n, R. split; [reflexivity |]. split; [exact ER | exact H].
Qed.

Definition tprov_ok (hp : Z) (Sm : list entry) (f : Z) (n : nat) (want : list (Z * nat * list src)) : bool :=
  match trees f with
  | Some t =>
      within_all hp t want
      && match seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n) with
         | Some _ => true
         | None => false
         end
  | None => false
  end.

Theorem prov_trees_exec : forall hp Sm f n want,
  tsums_ok Sm = true ->
  tprov_ok hp Sm f n want = true ->
  exists tree,
    trees f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) want ->
       (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                       /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
       /\ forall d Or fuel s tr o,
            exec_r uo bo trees tbl d f Or fuel s tr o ->
            forall x v, In (p, x) tr -> nth_error (cstk x) k = Some v ->
            from (cloc s) (alloc_in uo bo trees tbl alloc d f Or fuel s tr o)
                 (alloc_in_sz uo bo trees tbl alloc d f Or fuel s tr o) l v.
Proof.
  intros hp Sm f n want Hs Hp. unfold tprov_ok in Hp.
  destruct (trees f) as [t|] eqn:Et; [| discriminate Hp].
  apply andb_prop in Hp. destruct Hp as [Hh Ha].
  destruct (seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n)) as [R|] eqn:ER; [| discriminate Ha].
  exists t. split; [reflexivity |].
  intros p k l Hw. split.
  - exact (within_at_sound hp t p k l (within_all_sound hp t want Hh _ Hw)).
  - intros d Or fuel s tr o E x v Hx Hn.
    destruct (prov_exec uo bo trees tbl alloc (sm_of Sm) K (tsums_ok_sound Sm Hs)
                d f Or fuel s tr o E (note_chk want) (note_chk_stk want) t n R Et ER) as [Hnoted _].
    exact (noted_chk _ _ _ want tr Hnoted p k l x v Hw Hx Hn).
Qed.

(* The same of a run that has COME TO a state `x` standing at a listed byte
   (GuardProv.v's `exec_r_upto`): only the calls the run met before `x` are
   asked about, and what the allocator left was left before the run came to
   `x` (`alloc_before`). *)
Theorem prov_trees_upto : forall hp Sm f n want,
  tsums_ok Sm = true ->
  tprov_ok hp Sm f n want = true ->
  exists tree,
    trees f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) want ->
       (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                       /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
       /\ forall d Or fuel s t1 x,
            exec_r_upto uo bo trees tbl d f Or fuel s t1 p x ->
            forall v, nth_error (cstk x) k = Some v ->
            from (cloc s) (alloc_before uo bo trees tbl alloc d tree Or t1 x)
                 (alloc_before_sz uo bo trees tbl alloc d tree Or t1 x) l v.
Proof.
  intros hp Sm f n want Hs Hp. unfold tprov_ok in Hp.
  destruct (trees f) as [t|] eqn:Et; [| discriminate Hp].
  apply andb_prop in Hp. destruct Hp as [Hh Ha].
  destruct (seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n)) as [R|] eqn:ER; [| discriminate Ha].
  exists t. split; [reflexivity |].
  intros p k l Hw. split.
  - exact (within_at_sound hp t p k l (within_all_sound hp t want Hh _ Hw)).
  - intros d Or fuel s t1 x E v Hn.
    destruct (prov_upto uo bo trees tbl alloc (sm_of Sm) K (tsums_ok_sound Sm Hs)
                d f Or fuel s t1 p x E (note_chk want) (note_chk_stk want) t n R Et ER)
      as (nd & a & Hp & Hnn & Hsim).
    apply (noted_chk _ _ _ want [(p, x)]) with (p := p) (k := k) (x := x);
      [| exact Hw | left; reflexivity | exact Hn].
    intros p' x' [Hx | []]. injection Hx as <- <-.
    exists nd, a. split; [exact Hp | split; [exact Hnn | exact Hsim]].
Qed.

End Trees.

(* ══ THE MODULE'S TREES, READ ONCE ═════════════════════════════════════ *)

(* `module_tree wasm f` reads the module's sections again for every `f`. A
   statement about hundreds of functions reads them once: `module_trees` is
   the list of every function's tree, and each entry of it is what
   `module_tree` gives for that index (`module_trees_sound`). *)

(* A table of trees: the first under an index. *)
Fixpoint tab (T : list (Z * list node)) (x : Z) : option (list node) :=
  match T with
  | [] => None
  | ft :: r => if fst ft =? x then Some (snd ft) else tab r x
  end.

Lemma tab_in : forall T x t, tab T x = Some t -> In (x, t) T.
Proof.
  induction T as [|[y t0] r IH]; intros x t H; [discriminate H |].
  cbn [tab fst snd] in H. destruct (y =? x) eqn:E.
  - apply Z.eqb_eq in E. subst y. injection H as <-. left. reflexivity.
  - right. exact (IH x t H).
Qed.

Lemma somes_in : forall (A : Type) (l : list (option A)) (a : A), In a (somes l) -> In (Some a) l.
Proof.
  intros A l. induction l as [|[b|] r IH]; intros a H; cbn [somes] in H.
  - destruct H.
  - destruct H as [-> | H]; [left; reflexivity | right; exact (IH a H)].
  - right. exact (IH a H).
Qed.

Lemma combine_seq_nth : forall (A : Type) (l : list A) (b k : nat) (e : A),
  In (k, e) (combine (seq b (length l)) l) -> (b <= k)%nat /\ nth_error l (k - b) = Some e.
Proof.
  intros A l. induction l as [|x r IH]; intros b k e H; [destruct H |].
  cbn [length seq combine] in H. destruct H as [H | H].
  - injection H as <- <-. split; [lia |]. rewrite Nat.sub_diag. reflexivity.
  - destruct (IH (S b) k e H) as [Hle Hn]. split; [lia |].
    replace (k - b)%nat with (S (k - S b)) by lia. exact Hn.
Qed.

Definition tree_entry (ty im fu : list Z) (nimp : nat) (ke : nat * list Z) : option (Z * list node) :=
  match entry_body (snd ke) with
  | Some body =>
      match tree_of ty im fu body with
      | Some tree => if incb (poss tree) then Some (Z.of_nat nimp + Z.of_nat (fst ke), tree) else None
      | None => None
      end
  | None => None
  end.

Definition module_trees (wasm : list Z) : list (Z * list node) :=
  match module_sections wasm with
  | Some ss =>
      match code_of ss with
      | Some (nimp, es) =>
          somes (map (tree_entry (section_of 1 ss) (section_of 2 ss) (section_of 3 ss) nimp)
                     (combine (seq 0 (length es)) es))
      | None => []
      end
  | None => []
  end.

Lemma module_trees_sound : forall wasm f t,
  In (f, t) (module_trees wasm) -> module_tree wasm f = Some t.
Proof.
  intros wasm f t H. unfold module_trees in H. unfold module_tree, sections_of.
  destruct (module_sections wasm) as [ss|] eqn:Es; [| destruct H].
  cbv beta iota zeta in H |- *.
  destruct (code_of ss) as [[nimp es]|] eqn:Ec; [| destruct H].
  apply somes_in in H. apply in_map_iff in H. destruct H as ([k e] & He & Hin).
  apply combine_seq_nth in Hin. destruct Hin as [_ Hn]. rewrite Nat.sub_0_r in Hn.
  unfold tree_entry in He. cbn [fst snd] in He.
  destruct (entry_body e) as [body|] eqn:Eb; [| discriminate He].
  destruct (tree_of (section_of 1 ss) (section_of 2 ss) (section_of 3 ss) body) as [tree|] eqn:Et;
    [| discriminate He].
  destruct (incb (poss tree)) eqn:Ei; [| discriminate He]. injection He as <- <-.
  unfold body_at. cbv beta iota zeta.
  replace (Z.of_nat nimp + Z.of_nat k - Z.of_nat nimp) with (Z.of_nat k) by lia.
  destruct (Z.of_nat k <? 0) eqn:E0; [apply Z.ltb_lt in E0; lia |].
  rewrite Nat2Z.id, Hn, Eb, Et, Ei. reflexivity.
Qed.

(* The trees of the listed functions, out of the table: for the proposals
   (`propose`, `collect`). *)
Definition tab_trees_of (T : list (Z * list node)) (L : list (Z * nat)) : list tent :=
  somes (map (fun xn : Z * nat =>
                match tab T (fst xn) with
                | Some t => Some (fst xn, snd xn, t)
                | None => None
                end) L).

(* `MT` is the list of the module's trees (a computation the kernel runs
   once), and the two checks are run on it. Then every function accounted
   for is the tree the kernel reads from the module for that index, and at
   every listed byte of `f` the address is one of the named sources, in
   every execution through the calls of the functions in the table. *)
Theorem prov_module_exec : forall wasm MT alloc K hp Sm f n want,
  module_trees wasm = MT ->
  tsums_ok (tab MT) alloc K Sm = true ->
  tprov_ok (tab MT) alloc K hp Sm f n want = true ->
  (forall x t, tab MT x = Some t -> module_tree wasm x = Some t)
  /\ exists tree,
       module_tree wasm f = Some tree
       /\ forall p k l, In (Z.of_nat p, k, l) want ->
          (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                          /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
          /\ forall uo bo tbl d Or fuel s tr o,
               exec_r uo bo (tab MT) tbl d f Or fuel s tr o ->
               forall x v, In (p, x) tr -> nth_error (cstk x) k = Some v ->
               from (cloc s) (alloc_in uo bo (tab MT) tbl alloc d f Or fuel s tr o)
                    (alloc_in_sz uo bo (tab MT) tbl alloc d f Or fuel s tr o) l v.
Proof.
  intros wasm MT alloc K hp Sm f n want EM Hs Hp.
  assert (Htab : forall x t, tab MT x = Some t -> module_tree wasm x = Some t).
  { intros x t H. apply module_trees_sound. rewrite EM. exact (tab_in MT x t H). }
  split; [exact Htab |].
  destruct (prov_trees_exec (fun _ _ => 0) (fun _ _ _ => 0) (tab MT) [] alloc K hp Sm f n want Hs Hp)
    as (tree & Ht & H0).
  exists tree. split; [exact (Htab f tree Ht) |].
  intros p k l Hw. split; [exact (proj1 (H0 p k l Hw)) |].
  intros uo bo tbl d Or fuel s tr o E x v Hx Hn.
  destruct (prov_trees_exec uo bo (tab MT) tbl alloc K hp Sm f n want Hs Hp) as (tree' & _ & H).
  exact (proj2 (H p k l Hw) d Or fuel s tr o E x v Hx Hn).
Qed.

Print Assumptions prov_module_exec.

(* ══ ONE COMPUTATION PER MODULE ════════════════════════════════════════ *)

(* `prov_module_exec` is handed the list of trees as a term. Written back
   as a term, the trees of a module took gigabytes (a node holds its byte as
   a unary natural), and left as `module_trees wasm` the kernel's machine
   worked them out again for every statement. So the checks of a module are
   ONE computation: the trees are made once inside it, the summaries are
   checked, and every listed function's list of accesses is checked. What it
   is handed is the module's bytes, the summaries and the lists (their bytes
   are binary integers): no tree is written anywhere. *)
Definition ask : Type := (Z * nat * list (Z * nat * list src))%type.

(* How many parameters the module's own type, import and function sections
   give a function. `SParam i` of an entry of `asks` is a PARAMETER only when
   the number the entry carries is that one, so `all_ok` asks it. *)
Definition module_sigs (wasm : list Z) : option (list (nat * nat) * list Z) :=
  let ss := sections_of wasm in
  match type_section (section_of 1 ss), import_section (section_of 2 ss),
        function_section (section_of 3 ss) with
  | Some ts, Some ims, Some fs => Some (ts, ims ++ fs)
  | _, _, _ => None
  end.

Definition params_from (sg : option (list (nat * nat) * list Z)) (f : Z) : option nat :=
  match sg with
  | Some (ts, fs) => option_map fst (sig_in ts fs f)
  | None => None
  end.

Definition params_of_module (wasm : list Z) (f : Z) : option nat := params_from (module_sigs wasm) f.

Definition params_ok (sg : option (list (nat * nat) * list Z)) (f : Z) (n : nat) : bool :=
  match params_from sg f with
  | Some m => Nat.eqb m n
  | None => false
  end.

Definition all_ok (wasm : list Z) (alloc : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask) : bool :=
  let MT := module_trees wasm in
  let sg := module_sigs wasm in
  tsums_ok (tab MT) alloc K Sm
  && forallb (fun a : ask => params_ok sg (fst (fst a)) (snd (fst a))
                             && tprov_ok (tab MT) alloc K hp Sm (fst (fst a)) (snd (fst a)) (snd a)) asks.

(* What to state, computed the same way (nothing is proved of it: `all_ok`
   checks what it returns): the summaries of the functions `L` lists (index,
   parameters), and per function of `asked` (index, parameters) the accesses
   `collect` finds. *)
Definition propose_all (wasm : list Z) (alloc : Z) (K : nat) (hp : Z) (L : list (Z * nat)) (r p : nat)
  (asked : list (Z * nat)) : list entry * list ask :=
  let MT := module_trees wasm in
  let Sm := propose alloc K (tab_trees_of MT L) r p in
  (Sm, map (fun fn : Z * nat =>
              (fst fn, snd fn,
               match tab MT (fst fn) with Some t => collect alloc K hp Sm t (snd fn) | None => [] end)) asked).

Theorem prov_module_all : forall wasm alloc K hp Sm asks,
  all_ok wasm alloc K hp Sm asks = true ->
  forall f n want, In (f, n, want) asks ->
  params_of_module wasm f = Some n
  /\ exists tree,
    module_tree wasm f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) want ->
       (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                       /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
       /\ forall uo bo tbl d Or fuel s tr o,
            exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel s tr o ->
            forall x v, In (p, x) tr -> nth_error (cstk x) k = Some v ->
            from (cloc s) (alloc_in uo bo (tab (module_trees wasm)) tbl alloc d f Or fuel s tr o)
                 (alloc_in_sz uo bo (tab (module_trees wasm)) tbl alloc d f Or fuel s tr o) l v.
Proof.
  intros wasm alloc K hp Sm asks H f n want Hin. unfold all_ok in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [Hs Hp]. rewrite forallb_forall in Hp.
  specialize (Hp (f, n, want) Hin). cbn [fst snd] in Hp.
  apply andb_prop in Hp. destruct Hp as [Hn Hp]. split.
  - unfold params_ok in Hn. unfold params_of_module.
    destruct (params_from (module_sigs wasm) f) as [m|]; [| discriminate Hn].
    apply Nat.eqb_eq in Hn. subst m. reflexivity.
  - exact (proj2 (prov_module_exec wasm (module_trees wasm) alloc K hp Sm f n want eq_refl Hs Hp)).
Qed.

(* Every function the table accounts for is the tree the kernel reads from
   the module for that index (so `exec_r` over the table is an execution
   through the module's own functions, as far as `module_tree` reads them). *)
Theorem module_table : forall wasm x t,
  tab (module_trees wasm) x = Some t -> module_tree wasm x = Some t.
Proof.
  intros wasm x t H. apply module_trees_sound. exact (tab_in (module_trees wasm) x t H).
Qed.

Print Assumptions prov_module_all.

(* ══ ONE STATEMENT PER MODULE, UP TO A STATE ═══════════════════════════ *)

(* What a module's file states, as ONE proposition: function `alloc` of the
   module IS the allocator and `hp` what its frontier global starts as
   (GuardFunction.v's `module_heap`), the module has ONE memory, its own
   (`one_memory`), and the one computation accepted the summaries and the
   lists. There is no list without the lemma about the numbers the list was
   made with. *)
Definition module_prov (wasm : list Z) (alloc : Z) (K : nat) (hp : Z) (Sm : list entry) (asks : list ask)
  : Prop :=
  module_heap wasm alloc hp /\ one_memory wasm = true /\ all_ok wasm alloc K hp Sm asks = true.

(* Of a module so stated. Function `alloc` is the allocator and `hp` the
   heap's start; and for every listed byte of every listed function: a load
   or a store starts there that reaches no further past its address than
   each named source allows; and whenever a run of the function has COME TO
   that byte -- the calls it met before answered by executions that ended,
   NOTHING asked of the call it may stand at or of any later one -- the
   address is one of the named sources: what that parameter held when the
   function was entered, a constant, or what a call of the allocator left
   BEFORE the run came there (with `n` on top of its stack, for `SSized n`). *)
Theorem module_prov_upto : forall wasm alloc K hp Sm asks,
  module_prov wasm alloc K hp Sm asks ->
  module_heap wasm alloc hp /\ one_memory wasm = true
  /\ forall f n want, In (f, n, want) asks ->
     params_of_module wasm f = Some n
     /\ exists tree,
       module_tree wasm f = Some tree
       /\ forall p k l, In (Z.of_nat p, k, l) want ->
          (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                          /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
          /\ forall uo bo tbl d Or fuel s t1 x,
               exec_r_upto uo bo (tab (module_trees wasm)) tbl d f Or fuel s t1 p x ->
               forall v, nth_error (cstk x) k = Some v ->
               from (cloc s)
                    (alloc_before uo bo (tab (module_trees wasm)) tbl alloc d tree Or t1 x)
                    (alloc_before_sz uo bo (tab (module_trees wasm)) tbl alloc d tree Or t1 x) l v.
Proof.
  intros wasm alloc K hp Sm asks [Hheap [Hmem H]]. split; [exact Hheap |]. split; [exact Hmem |].
  intros f n want Hin. unfold all_ok in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [Hs Hp]. rewrite forallb_forall in Hp.
  specialize (Hp (f, n, want) Hin). cbn [fst snd] in Hp.
  apply andb_prop in Hp. destruct Hp as [Hn Hp]. split.
  - unfold params_ok in Hn. unfold params_of_module.
    destruct (params_from (module_sigs wasm) f) as [m|]; [| discriminate Hn].
    apply Nat.eqb_eq in Hn. subst m. reflexivity.
  - destruct (prov_trees_upto (fun _ _ => 0) (fun _ _ _ => 0) (tab (module_trees wasm)) [] alloc K hp Sm f n want Hs Hp)
      as (tree & Ht & H0).
    exists tree. split; [exact (module_trees_sound wasm f tree (tab_in (module_trees wasm) f tree Ht)) |].
    intros p k l Hw. split; [exact (proj1 (H0 p k l Hw)) |].
    intros uo bo tbl d Or fuel s t1 x E v Hv.
    destruct (prov_trees_upto uo bo (tab (module_trees wasm)) tbl alloc K hp Sm f n want Hs Hp) as (tree' & Ht' & H).
    rewrite Ht in Ht'. injection Ht' as <-.
    exact (proj2 (H p k l Hw) d Or fuel s t1 x E v Hv).
Qed.

Print Assumptions module_prov_upto.
