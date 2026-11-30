(* Almide trust spine — the rules asked of a function's tree, said of a
   MODULE's bytes.

   GuardStaticTree.v, GuardHeaderTree.v, GuardHeaderFreshTree.v and
   GuardThrough.v each take a tree, an allocator's number and (the first) a
   heap's start, and say something of every run of that tree. Asked of a tree
   a tool hands over they say it of that tree, whatever module the tool had
   in mind. Here each is said with the module's bytes, the function's number
   and the allocator's number as the only terms:

     the tree is the one the kernel reads from the module's own code, type,
     import and function sections (GuardFunction.v's `module_tree`);

     the allocator's number names a function whose body, as the module ships
     it, decodes to the proven allocator (`is_allocator`), and the heap's
     start is what that allocator's frontier global starts as
     (`module_heap`);

     a local said to be a parameter is below the number of parameters the
     module's own type, import and function sections give the function
     (`fn_params`).

   The theorems are the four files' own, restated: nothing is proved here
   that they do not prove. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardThrough GuardStaticTree GuardHeaderTree GuardHeaderFreshTree.
Import ListNotations.
Open Scope Z_scope.

(* ── constant addresses below the heap's start ── *)

Definition function_statics (wasm : list Z) (f alloc : Z) (cs : list (nat * nat)) : Prop :=
  exists tree H0,
    module_tree wasm f = Some tree
    /\ module_heap wasm alloc H0
    /\ statics_tree_ok alloc H0 tree cs = true.

Theorem function_statics_run : forall wasm f alloc cs,
  function_statics wasm f alloc cs ->
  exists tree H0,
    module_tree wasm f = Some tree
    /\ module_heap wasm alloc H0
    /\ forall a p, In (a, p) cs ->
       exists fi off wd,
         reading_fin alloc a p tree = Some fi
         /\ acc_of fi = Some (off, wd)
         /\ forall uo bo O fuel s tr o,
              run uo bo O fuel tree s = (tr, o) ->
              forall x, In (p, x) tr ->
              (needs fi <= length (cstk x))%nat ->
              exists adr,
                addr_at fi (cstk x) adr
                /\ 0 <= u32 adr + off
                /\ u32 adr + off + wd <= H0.
Proof.
  intros wasm f alloc cs (tree & H0 & Ht & Hh & Hok).
  exists tree, H0. split; [exact Ht |]. split; [exact Hh |].
  unfold statics_tree_ok in Hok. apply andb_prop in Hok. destruct Hok as [Hinc Hall].
  intros a p Hin. rewrite forallb_forall in Hall.
  exact (static_tree_adequate alloc H0 a p tree (Hall (a, p) Hin) Hinc).
Qed.

(* ── a header word at what a parameter held when the run started ── *)

(* How many parameters function `f` takes, by the module's own sections. *)
Definition fn_params (wasm : list Z) (f : Z) : option nat :=
  let ss := sections_of wasm in
  match type_section (section_of 1 ss), import_section (section_of 2 ss),
        function_section (section_of 3 ss) with
  | Some ts, Some ims, Some fs => option_map fst (sig_in ts (ims ++ fs) f)
  | _, _, _ => None
  end.

(* The same against sections given beside the module. *)
Definition params_ok (types imps funcs : list Z) (f : Z) (np : nat) : bool :=
  match type_section types, import_section imps, function_section funcs with
  | Some ts, Some ims, Some fs =>
      match sig_in ts (ims ++ fs) f with
      | Some (np', _) => Nat.eqb np np'
      | None => false
      end
  | _, _, _ => false
  end.

Lemma params_ok_sound : forall wasm types imps funcs f np,
  module_ok wasm types imps funcs = true ->
  params_ok types imps funcs f np = true ->
  fn_params wasm f = Some np.
Proof.
  intros wasm types imps funcs f np Hm H.
  destruct (module_ok_sound wasm types imps funcs Hm) as (_ & E1 & E2 & E3).
  unfold fn_params. cbv zeta. rewrite E1, E2, E3. unfold params_ok in H.
  destruct (type_section types) as [ts|]; [| discriminate H].
  destruct (import_section imps) as [ims|]; [| discriminate H].
  destruct (function_section funcs) as [fs|]; [| discriminate H].
  destruct (sig_in ts (ims ++ fs) f) as [[np' nr]|]; [| discriminate H].
  apply Nat.eqb_eq in H. subst np'. reflexivity.
Qed.

Definition params_below (np : nat) (cs : list (nat * nat * Z)) : bool :=
  forallb (fun c => (0 <=? snd c) && (snd c <? Z.of_nat np)) cs.

Definition function_header_starts (wasm : list Z) (f alloc : Z) (cs : list (nat * nat * Z)) : Prop :=
  exists tree np,
    module_tree wasm f = Some tree
    /\ fn_params wasm f = Some np
    /\ params_below np cs = true
    /\ headers_start_ok alloc tree cs = true.

Theorem function_header_starts_run : forall wasm f alloc cs,
  function_header_starts wasm f alloc cs ->
  exists tree np,
    module_tree wasm f = Some tree
    /\ fn_params wasm f = Some np
    /\ forall a p n, In (a, p, n) cs ->
       0 <= n < Z.of_nat np
       /\ exists fi off wd,
            reading_fin alloc a p tree = Some fi
            /\ acc_of fi = Some (off, wd)
            /\ 0 <= off /\ 0 <= wd /\ off + wd <= 12
            /\ forall uo bo O fuel s tr o,
                 run uo bo O fuel tree s = (tr, o) ->
                 forall x, In (p, x) tr ->
                 (needs fi <= length (cstk x))%nat ->
                 addr_at fi (cstk x) (cloc s n).
Proof.
  intros wasm f alloc cs (tree & np & Ht & Hp & Hb & Hok).
  exists tree, np. split; [exact Ht |]. split; [exact Hp |].
  unfold headers_start_ok in Hok. apply andb_prop in Hok. destruct Hok as [Hinc Hall].
  intros a p n Hin. rewrite forallb_forall in Hall.
  unfold params_below in Hb. rewrite forallb_forall in Hb.
  specialize (Hb (a, p, n) Hin). cbn [snd] in Hb.
  apply andb_prop in Hb. destruct Hb as [H0 H1].
  apply Z.leb_le in H0. apply Z.ltb_lt in H1.
  split; [lia |].
  specialize (Hall (a, p, n) Hin). cbn [fst snd] in Hall.
  exact (header_start_adequate alloc a p tree n Hall Hinc).
Qed.

(* ── a header word of a block the run allocated, kept across calls ── *)

Definition function_header_fresh (wasm : list Z) (f alloc : Z) (cs : list (nat * nat)) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ (exists h, is_allocator wasm alloc h)
    /\ headers_fresh_tree_ok alloc tree cs = true.

Theorem function_header_fresh_run : forall wasm f alloc cs,
  function_header_fresh wasm f alloc cs ->
  exists tree,
    module_tree wasm f = Some tree
    /\ (exists h, is_allocator wasm alloc h)
    /\ forall a p, In (a, p) cs ->
       exists fi off wd,
         reading_fin alloc a p tree = Some fi
         /\ acc_of fi = Some (off, wd)
         /\ 0 <= off /\ 0 <= wd /\ off + wd <= 12
         /\ forall uo bo O fuel s tr o,
              run uo bo O fuel tree s = (tr, o) ->
              forall x, In (p, x) tr ->
              (needs fi <= length (cstk x))%nat ->
              exists adr,
                addr_at fi (cstk x) adr
                /\ based_run O alloc tree (HBFresh 0) tr x adr.
Proof.
  intros wasm f alloc cs (tree & Ht & Hal & Hok).
  exists tree. split; [exact Ht |]. split; [exact Hal |].
  unfold headers_fresh_tree_ok in Hok. apply andb_prop in Hok. destruct Hok as [Hinc Hall].
  intros a p Hin. rewrite forallb_forall in Hall.
  specialize (Hall (a, p) Hin). cbn [fst snd] in Hall.
  exact (header_fresh_tree_adequate alloc a p tree Hall Hinc).
Qed.

(* ── a range inside a block the path allocated, a call on the path or not ── *)

Definition function_through (wasm : list Z) (f alloc : Z) (a p : nat) (dst : bool) (k : nat) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ (exists h, is_allocator wasm alloc h)
    /\ tree_vc alloc a p tree dst (WFresh k).

Lemma module_tree_incb : forall wasm f tree,
  module_tree wasm f = Some tree -> incb (poss tree) = true.
Proof.
  intros wasm f tree H. unfold module_tree in H.
  destruct (module_sections wasm); [| discriminate H].
  cbv zeta in H.
  destruct (body_at (code_of (sections_of wasm)) f); [| discriminate H].
  destruct (tree_of _ _ _ _) as [t|]; [| discriminate H].
  destruct (incb (poss t)) eqn:E; [| discriminate H].
  injection H as <-. exact E.
Qed.

Theorem function_through_run : forall wasm f alloc a p dst k,
  function_through wasm f alloc a p dst k ->
  exists tree ws fi,
    module_tree wasm f = Some tree
    /\ (exists h, is_allocator wasm alloc h)
    /\ tree_reading_c alloc a p tree = WFound ws fi
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs fi <= length (cstk x))%nat ->
         exists lo n, crange fi dst (cstk x) = Some (lo, n)
                      /\ says O alloc tree (now_mem ws) (WFresh k) tr x lo n.
Proof.
  intros wasm f alloc a p dst k (tree & Ht & Hal & Hvc).
  destruct (adequate_tree alloc a p tree dst (WFresh k) (module_tree_incb wasm f tree Ht) Hvc)
    as (ws & fi & Hr & Hrun).
  exists tree, ws, fi. split; [exact Ht |]. split; [exact Hal |]. split; [exact Hr | exact Hrun].
Qed.

(* ══ FROM THE COMPUTATIONS A PROBE MAKES ════════════════════════════════

   The sections are the module's, the body is the function's code entry, the
   body reads as a tree; the allocator and the heap's start by `module_heap`
   (proved once a module); and the rule's own computation on that tree. *)

Lemma heap_allocator : forall wasm alloc H0,
  module_heap wasm alloc H0 -> exists h, is_allocator wasm alloc h.
Proof. intros wasm alloc H0 (h & Ha & _). exists h. exact Ha. Qed.

Lemma function_statics_intro : forall wasm types imps funcs f body alloc H0 cs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  module_heap wasm alloc H0 ->
  statics_tree_ok alloc H0 (tree_or_nil types imps funcs body) cs = true ->
  function_statics wasm f alloc cs.
Proof.
  intros wasm types imps funcs f body alloc H0 cs Hm Hb Hr Hh Hok.
  exists (tree_or_nil types imps funcs body), H0.
  pose proof Hok as Hok'. unfold statics_tree_ok in Hok'. apply andb_prop in Hok'. destruct Hok' as [Hinc _].
  split; [| split; [exact Hh | exact Hok]].
  exact (module_tree_intro wasm types imps funcs f body _ Hm Hb (tree_read_some types imps funcs body Hr) Hinc).
Qed.

Lemma function_header_starts_intro : forall wasm types imps funcs f body alloc np cs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  params_ok types imps funcs f np = true ->
  params_below np cs = true ->
  headers_start_ok alloc (tree_or_nil types imps funcs body) cs = true ->
  function_header_starts wasm f alloc cs.
Proof.
  intros wasm types imps funcs f body alloc np cs Hm Hb Hr Hf Hp Hok.
  exists (tree_or_nil types imps funcs body), np.
  pose proof Hok as Hok'. unfold headers_start_ok in Hok'. apply andb_prop in Hok'. destruct Hok' as [Hinc _].
  split; [| split; [| split; [exact Hp | exact Hok]]].
  - exact (module_tree_intro wasm types imps funcs f body _ Hm Hb (tree_read_some types imps funcs body Hr) Hinc).
  - exact (params_ok_sound wasm types imps funcs f np Hm Hf).
Qed.

Lemma function_header_fresh_intro : forall wasm types imps funcs f body alloc H0 cs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  module_heap wasm alloc H0 ->
  headers_fresh_tree_ok alloc (tree_or_nil types imps funcs body) cs = true ->
  function_header_fresh wasm f alloc cs.
Proof.
  intros wasm types imps funcs f body alloc H0 cs Hm Hb Hr Hh Hok.
  exists (tree_or_nil types imps funcs body).
  pose proof Hok as Hok'. unfold headers_fresh_tree_ok in Hok'. apply andb_prop in Hok'. destruct Hok' as [Hinc _].
  split; [| split; [exact (heap_allocator wasm alloc H0 Hh) | exact Hok]].
  exact (module_tree_intro wasm types imps funcs f body _ Hm Hb (tree_read_some types imps funcs body Hr) Hinc).
Qed.

Lemma function_through_intro : forall wasm types imps funcs f body alloc H0 a p dst k,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_read types imps funcs body = true ->
  incb (poss (tree_or_nil types imps funcs body)) = true ->
  module_heap wasm alloc H0 ->
  tree_vc alloc a p (tree_or_nil types imps funcs body) dst (WFresh k) ->
  function_through wasm f alloc a p dst k.
Proof.
  intros wasm types imps funcs f body alloc H0 a p dst k Hm Hb Hr Hinc Hh Hvc.
  exists (tree_or_nil types imps funcs body).
  split; [| split; [exact (heap_allocator wasm alloc H0 Hh) | exact Hvc]].
  exact (module_tree_intro wasm types imps funcs f body _ Hm Hb (tree_read_some types imps funcs body Hr) Hinc).
Qed.

Print Assumptions function_statics_run.
Print Assumptions function_header_starts_run.
Print Assumptions function_header_fresh_run.
Print Assumptions function_through_run.
