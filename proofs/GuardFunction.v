(* Almide trust spine — one statement about one function OF ONE MODULE.

   The theorems of GuardPathAdequate.v, GuardRulesAdequate.v and
   GuardWrites.v are about a TREE: any tree. That the tree is the one a
   module's function has was said next to them, by computations of their own
   (`module_ok`, `body_ok`, `tree_of`, `incb`), and put together outside the
   kernel. This file puts them together inside it:

     `module_tree`     the tree of function `f` of a module, read by the
                       kernel from the module's own bytes: its sections
                       (GuardModule.v), the function's body in the code
                       section, the body as a tree with the arities the
                       type, import and function sections give
                       (GuardPathAdequate.v's `tree_of`), and no two
                       instructions of the tree at one place (`incb`).

     `function_keeps`  what GuardWrites.v's `keeps_others` says, of THAT
                       tree: a closed statement whose only terms are the
                       module's bytes, the function's number, the
                       allocator's number and the heap's start.

     `one_memory`      the module declares one linear memory, 32-bit and not
                       shared, and imports none: what every statement here
                       takes a load or a store to be an access of.

   And a second thing a tree says of itself:

     `never_set`       no instruction of the tree assigns local `l`
                       (`local.set`, `local.tee`);
     `local_kept`      then in every state of every run of the tree local
                       `l` holds what it held at the start: for a parameter,
                       the argument the function was called with.

     `writes_kept_args`
                       GuardWrites.v's `writes_kept_held`, for a function
                       every one of whose named locals it never assigns: the
                       twelve bytes it may write besides are then the twelve
                       at an address it was HANDED, said of the state it was
                       entered in and not of the states its writes are come
                       to in. A local the function moves (a position it
                       writes through and advances) is not such a local.

   What is NOT here: that the allocator's number names the allocator, and
   that the heap's start is the module's (both are still given); that an
   address a function is handed is a block's; what is written into the
   twelve bytes. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE TREE OF A MODULE'S FUNCTION ═══════════════════════════════════ *)

Definition module_tree (wasm : list Z) (f : Z) : option (list node) :=
  let ss := sections_of wasm in
  match module_sections wasm with
  | Some _ =>
      match body_at (code_of ss) f with
      | Some body =>
          match tree_of (section_of 1 ss) (section_of 2 ss) (section_of 3 ss) body with
          | Some tree => if incb (poss tree) then Some tree else None
          | None => None
          end
      | None => None
      end
  | None => None
  end.

(* The computations made next to the theorems so far are enough for it. *)
Lemma module_tree_intro : forall wasm types imps funcs f body tree,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_of types imps funcs body = Some tree ->
  incb (poss tree) = true ->
  module_tree wasm f = Some tree.
Proof.
  intros wasm types imps funcs f body tree Hm Hb Ht Hi.
  destruct (module_ok_sound wasm types imps funcs Hm) as (Es & E1 & E2 & E3).
  unfold module_tree. rewrite Es. cbv zeta.
  rewrite (body_ok_sound _ _ _ Hb). rewrite E1, E2, E3, Ht, Hi. reflexivity.
Qed.

(* ══ ONE MEMORY, 32-BIT, NOT SHARED ════════════════════════════════════ *)

(* The memories a module imports: counted with GuardSigs.v's reading of the
   import section's entries (a memory's limits there are read with flag 0 or
   1 only, so a shared or a 64-bit imported memory is not read at all). *)
Fixpoint mem_imports (n : nat) (bs : list Z) : option nat :=
  match n with
  | O => match bs with [] => Some O | _ :: _ => None end
  | S k =>
      match name bs with
      | Some r1 =>
          match name r1 with
          | Some (0 :: r2) =>
              match uleb 5 r2 with Some (_, r3) => mem_imports k r3 | None => None end
          | Some (1 :: rt :: r2) =>
              if (rt =? 112) || (rt =? 111) then
                match limits r2 with Some r3 => mem_imports k r3 | None => None end
              else None
          | Some (2 :: r2) =>
              match limits r2 with
              | Some r3 => match mem_imports k r3 with Some c => Some (S c) | None => None end
              | None => None
              end
          | Some (3 :: vt :: mu :: r2) =>
              if is_valtype vt && ((mu =? 0) || (mu =? 1)) then mem_imports k r2 else None
          | Some (4 :: 0 :: r2) =>
              match uleb 5 r2 with Some (_, r3) => mem_imports k r3 | None => None end
          | _ => None
          end
      | None => None
      end
  end.

Definition imported_memories (imps : list Z) : option nat :=
  match imps with
  | [] => Some O
  | _ =>
      match uleb 5 imps with
      | Some (n, r) => match sized n r with Some k => mem_imports k r | None => None end
      | None => None
      end
  end.

(* The memory section: a count and, per memory, its limits. One memory whose
   flag is 0 (a minimum) or 1 (a minimum and a maximum): 3 would be shared,
   4 and above 64-bit. *)
Definition declared_memory (mems : list Z) : bool :=
  match mems with
  | n :: flag :: _ => (n =? 1) && ((flag =? 0) || (flag =? 1))
  | _ => false
  end.

Definition one_memory (wasm : list Z) : bool :=
  match module_sections wasm with
  | Some ss =>
      match imported_memories (section_of 2 ss) with
      | Some O => declared_memory (section_of 5 ss)
      | _ => false
      end
  | None => false
  end.

(* ══ ONE FUNCTION OF ONE MODULE ════════════════════════════════════════ *)

Definition function_keeps (wasm : list Z) (f alloc H0 : Z) : Prop :=
  one_memory wasm = true
  /\ exists tree, module_tree wasm f = Some tree /\ keeps_others alloc H0 tree.

Theorem function_keeps_intro : forall wasm types imps funcs f body tree alloc H0 J,
  one_memory wasm = true ->
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_of types imps funcs body = Some tree ->
  incb (poss tree) = true ->
  covered tree J = true ->
  Forall (judged alloc H0 tree) J ->
  function_keeps wasm f alloc H0.
Proof.
  intros wasm types imps funcs f body tree alloc H0 J H1 Hm Hb Ht Hi Hc HJ.
  split; [exact H1 |]. exists tree. split.
  - exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hi).
  - exact (writes_kept alloc H0 tree J Hc HJ).
Qed.

Print Assumptions function_keeps_intro.

(* ══ A LOCAL THE TREE NEVER ASSIGNS ════════════════════════════════════ *)

Definition sets (l : Z) (i : plain) : bool :=
  match i with
  | QSet x => x =? l
  | QTee x => x =? l
  | _ => false
  end.

Definition never_set (tree : list node) (l : Z) : bool :=
  forallb (fun e => negb (sets l (snd e))) (plains tree).

Lemma pstep1_loc : forall uo bo i s s' l,
  pstep1 uo bo i s = Some s' -> sets l i = false -> cloc s' l = cloc s l.
Proof.
  intros uo bo i s s' l E Hs.
  destruct i as [ | x | x | x | g | g | z | z | op | op | op off | op off | | | | ]; cbn [pstep1] in E;
    cbn [sets] in Hs.
  all: try (injection E as <-; reflexivity).
  all: destruct (cstk s) as [|v1 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; cbn [cloc]; unfold upd_loc; rewrite Hs; reflexivity).
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v2 st]; cbv beta iota in E; try discriminate E.
  all: try (injection E as <-; reflexivity).
  all: destruct st as [|v3 st]; [discriminate E |]; injection E as <-; reflexivity.
Qed.

Section KeptLocal.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.
Variable l : Z.
Variable v0 : Z.

Definition holds (y : cst) : Prop := cloc y l = v0.

Definition list_lkept (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  holds s ->
  (forall q i, In (q, i) (plains ns) -> sets l i = false) ->
  (forall q y, In (q, y) t -> holds y) /\ (forall s', outst o s' -> holds s').

Definition node_lkept (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) ->
  holds s ->
  (forall q i, In (q, i) (plains1 n) -> sets l i = false) ->
  (forall q y, In (q, y) t -> holds y) /\ (forall s', outst o s' -> holds s').

Lemma node_lkept_step : forall f, list_lkept f -> node_lkept f.
Proof.
  intros f IH n s t o E Hs Hm.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
      subst s1. unfold holds. rewrite (pstep1_loc uo bo i s s' l Ei (Hm pos i (or_introl eq_refl))). exact Hs.
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) tb ob Eb Hs (fun q i Hi => Hm q i Hi)) as [He Ho].
    split.
    + intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
    + intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & El & _ & _).
      unfold holds. rewrite El. exact (Ho sb Hsb).
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    assert (Hleave : forall t' o', ((pos, s) :: tb, leave res (cstk s) ob) = (t', o') ->
              (forall q y, In (q, y) t' -> holds y) /\ (forall s', outst o' s' -> holds s')).
    { intros t' o' E'. injection E' as <- <-.
      destruct (IH body (with_stk s []) tb ob Eb Hs (fun q i Hi => Hm q i Hi)) as [He Ho].
      split.
      - intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      - intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & El & _ & _).
        unfold holds. rewrite El. exact (Ho sb Hsb). }
    destruct ob as [sb | [|lb] sb | sb | |]; try exact (Hleave t o E).
    (* a branch to the loop: its body once more *)
    clear Hleave.
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E as <- <-.
    destruct (IH body (with_stk s []) tb (OBr 0 sb) Eb Hs (fun q i Hi => Hm q i Hi)) as [He Ho].
    destruct (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' Er (Ho sb eq_refl)
                (fun q i Hi => Hm q i (plains_one _ _ Hi))) as [He' Ho'].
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
      destruct (IH _ (with_stk s []) tb ob Eb Hs (fun q i Hi => Hm q i (Hsub _ Hi))) as [He Ho].
      split.
      * intros q y [Eq | Hy]; [injection Eq as _ <-; exact Hs | exact (He q y Hy)].
      * intros s' Hs'. destruct (leave_outst res st ob s' Hs') as (sb & Hsb & El & _ & _).
        unfold holds. rewrite El. exact (Ho sb Hsb).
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
  - (* a call *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. exact Hs.
  - (* `memory.size`, `memory.grow` *)
    injection E as <- <-. split.
    + intros q y [Eq | []]. injection Eq as _ <-. exact Hs.
    + intros s' Ho. destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction].
      subst s'. destruct wm; exact Hs.
Qed.

Theorem lkept : forall f, list_lkept f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr Hs Hm; cbn [run] in Hr.
  - injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; contradiction].
  - destruct ns as [|n r].
    + injection Hr as <- <-. split; [intros q y [] | intros s' Ho; cbn [outst] in Ho; subst s'; exact Hs].
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct o1 as [s2 | lb s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        destruct (node_lkept_step f IH n s t1 (ONext s2) E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi)))
          as [He1 Ho1].
        destruct (IH r s2 t2 o2 E2 (Ho1 s2 eq_refl) (fun q i Hi => Hm q i (plains_rest n r _ Hi)))
          as [He2 Ho2].
        split; [| exact Ho2].
        intros q y Hy. apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (He1 q y Hy) | exact (He2 q y Hy)].
      * injection Hr as <- <-.
        exact (node_lkept_step f IH n s t1 _ E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi))).
      * injection Hr as <- <-.
        exact (node_lkept_step f IH n s t1 _ E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi))).
      * injection Hr as <- <-.
        exact (node_lkept_step f IH n s t1 _ E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi))).
      * injection Hr as <- <-.
        exact (node_lkept_step f IH n s t1 _ E1 Hs (fun q i Hi => Hm q i (plains_first n r _ Hi))).
Qed.

End KeptLocal.

(* In every state of every run of a tree that never assigns `l`, `l` holds
   what it held at the start. *)
Theorem local_kept : forall uo bo O fuel tree s tr o l,
  run uo bo O fuel tree s = (tr, o) ->
  never_set tree l = true ->
  (forall q y, In (q, y) tr -> cloc y l = cloc s l)
  /\ (forall s', outst o s' -> cloc s' l = cloc s l).
Proof.
  intros uo bo O fuel tree s tr o l Hr Hn.
  apply (lkept uo bo O l (cloc s l) fuel tree s tr o Hr eq_refl).
  intros q i Hi. unfold never_set in Hn. rewrite forallb_forall in Hn.
  specialize (Hn (q, i) Hi). cbn [snd] in Hn. apply negb_true_iff in Hn. exact Hn.
Qed.

Print Assumptions local_kept.

(* ══ WRITES TO THE TWELVE BYTES AT AN ADDRESS THE FUNCTION WAS HANDED ══ *)

Definition base_local (b : hbase) : option Z :=
  match b with
  | HBLocal l => Some l
  | HBWrap l => Some l
  | HBFresh _ => None
  end.

(* Every local the certificates name is one the tree never assigns. *)
Definition args_only (tree : list node) (J : list wcert) : bool :=
  forallb (fun c => match snd c with
                    | Some b => match base_local b with
                                | Some l => never_set tree l
                                | None => false
                                end
                    | None => true
                    end) J.

(* `held` reads only the named local. *)
Lemma held_same_local : forall b l x y z,
  base_local b = Some l -> cloc x l = cloc y l -> held b x z -> held b y z.
Proof.
  intros b l x y z Eb El H. destruct b as [l' | l' | k]; cbn [base_local] in Eb; try discriminate Eb;
    injection Eb as ->; cbn [held] in *; rewrite <- El; exact H.
Qed.

(* `P`: bytes as in `keeps_others` that are, besides, not among the twelve
   at an address a named local held WHEN THE FUNCTION WAS ENTERED. *)
Definition keeps_but_args (alloc H0 : Z) (tree : list node) (J : list wcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c b, In c J -> snd c = Some b -> forall z, P z -> ~ held b s z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_args : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  args_only tree J = true ->
  keeps_but_args alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ Ha uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow Hheld.
  apply (writes_kept_held alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow).
  intros c b Hc Eb y Hy z Hz Hh.
  unfold args_only in Ha. rewrite forallb_forall in Ha. specialize (Ha c Hc). rewrite Eb in Ha.
  destruct (base_local b) as [l|] eqn:El; [| discriminate Ha].
  destruct (local_kept uo bo O fuel tree s tr o l Hr Ha) as [Hk _].
  apply (Hheld c b Hc Eb z Hz).
  exact (held_same_local b l y s z El (Hk _ y Hy) Hh).
Qed.

Print Assumptions writes_kept_args.

Definition function_keeps_args (wasm : list Z) (f alloc H0 : Z) (J : list wcert) : Prop :=
  one_memory wasm = true
  /\ exists tree, module_tree wasm f = Some tree /\ keeps_but_args alloc H0 tree J.

Theorem function_keeps_args_intro : forall wasm types imps funcs f body tree alloc H0 J,
  one_memory wasm = true ->
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_of types imps funcs body = Some tree ->
  incb (poss tree) = true ->
  covered tree (map fst J) = true ->
  Forall (judged_h alloc H0 tree) J ->
  args_only tree J = true ->
  function_keeps_args wasm f alloc H0 J.
Proof.
  intros wasm types imps funcs f body tree alloc H0 J H1 Hm Hb Ht Hi Hc HJ Ha.
  split; [exact H1 |]. exists tree. split.
  - exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hi).
  - exact (writes_kept_args alloc H0 tree J Hc HJ Ha).
Qed.

Print Assumptions function_keeps_args_intro.
