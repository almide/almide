(* Almide trust spine — writes into the payload of a block a local holds.

   GuardWrites.v judges a write against a block the run's own calls of the
   allocator returned, below the heap, or (`judged_h`) the twelve bytes at an
   address a local holds. Most writes it has no statement for are of a fourth
   kind: into the PAYLOAD of the block a local holds, inside the length that
   block's header holds -- an element stored in place, bytes copied into a
   buffer the function was handed. The path rule already judges those
   (GuardPath.v's `WLen h v`; GuardPathAdequate.v ties it to every run of the
   function's tree). Here that statement joins the class:

     `place`        where a write may land besides the run's fresh blocks and
                    below the heap: nowhere (`PNone`), the twelve bytes at
                    what a local holds (`PHead`), the payload of the block a
                    local points at, by the length its header holds in a
                    memory the run had (`PPay`);
     `judged_p`     a write's statement about every run, with its place;
     `judged_pay`   the path rule's `WLen` statement is one (`PPay`);
     `writes_kept_placed`
                    every writing instruction named and judged: the function
                    leaves alone every byte in none of the places;
     `writes_kept_given`
                    the same in terms of the state the function was ENTERED
                    in, when every local named is one the tree never assigns
                    (`given_only`): the addresses are the ones the function
                    was handed;
     `function_keeps_given`
                    the closed statement about a function of a module.

   What `PPay` does NOT say. The length is the one the header at that address
   holds in a memory the run had (the path rule's `now` says which; here only
   that it is one of the run's). Nothing says the address is a block's, and
   nothing here stops the function from writing the header's length word and
   then writing inside the larger payload: the byte asked about must lie
   outside the payload by the length the header holds in EVERY state of the
   run, and that payload must lie in the address space in every state
   (`in_pay` counts a payload that does not as holding every byte). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction.
Import ListNotations.
Open Scope Z_scope.

Inductive place : Type :=
| PNone
| PHead (b : hbase)
| PPay (h : Z).

(* `z` is a payload byte of the block at `B` by the length the block's header
   holds in the memory of some state of the run -- or that payload does not
   lie in the address space, and then nothing is said of where `z` is. *)
Definition in_pay (tr : trace) (B z : Z) : Prop :=
  exists q y, In (q, y) tr
    /\ (u32 B + PAYLOAD + mload (cmem y) 40 (u32 B + 4) <= M32 ->
        u32 B + PAYLOAD <= z < u32 B + PAYLOAD + mload (cmem y) 40 (u32 B + 4)).

Definition placed (tr : trace) (pl : place) (x : cst) (z : Z) : Prop :=
  match pl with
  | PNone => False
  | PHead b => held b x z
  | PPay h => in_pay tr (cloc x h) z
  end.

Definition wsafe_p (O : orc) (alloc H0 : Z) (tree : list node) (tr : trace) (pl : place)
    (x : cst) (lo n : Z) : Prop :=
  in_space O alloc tree tr ->
  forall z, lo <= z < lo + n ->
    in_fresh O alloc tree tr z \/ z < H0 \/ placed tr pl x z.

(* A write, the access it is, and its place. *)
Definition pcert : Type := (nat * fin * place)%type.

Definition judged_p (alloc H0 : Z) (tree : list node) (c : pcert) : Prop :=
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    forall x, In (fst (fst c), x) tr ->
    (needs (snd (fst c)) <= length (cstk x))%nat ->
    exists lo n, crange (snd (fst c)) true (cstk x) = Some (lo, n)
                 /\ wsafe_p O alloc H0 tree tr (snd c) x lo n.

Definition place_of (ob : option hbase) : place :=
  match ob with
  | Some b => PHead b
  | None => PNone
  end.

(* GuardWrites.v's statements are of this class. *)
Lemma judged_p_of_h : forall alloc H0 tree p fi ob,
  judged_h alloc H0 tree (p, fi, ob) -> judged_p alloc H0 tree (p, fi, place_of ob).
Proof.
  intros alloc H0 tree p fi ob Hj uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hj uo bo O fuel s tr o Hr x Hx Hn) as (lo & n & Hc & Hs).
  exists lo, n. split; [exact Hc |]. intros Hsp z Hz.
  (* GuardWrites.v's statement is of the blocks allocated before the write;
     here that is only read as "a block the run allocated". *)
  destruct (Hs (in_space_before O alloc tree tr _ Hsp) z Hz) as [Hf | [Hl | Hh]];
    [left; exact (in_fresh_before O alloc tree tr _ z Hf) | right; left; exact Hl |].
  right. right. cbn [snd]. destruct ob as [b|]; [exact Hh | contradiction].
Qed.

Lemma judged_p_plain : forall alloc H0 tree p fi,
  judged alloc H0 tree (p, fi) -> judged_p alloc H0 tree (p, fi, PNone).
Proof.
  intros alloc H0 tree p fi Hj.
  exact (judged_p_of_h alloc H0 tree p fi None (judged_plain alloc H0 tree p fi Hj)).
Qed.

(* The path rule, a statement against the block a local holds. *)
Lemma judged_pay : forall alloc H0 a p tree bs rest h v fi,
  incb (poss tree) = true ->
  same_reading alloc a p tree bs rest ->
  path_vc alloc bs rest true (WLen h v) ->
  fin_is alloc bs rest fi = true ->
  judged_p alloc H0 tree (p, fi, PPay h).
Proof.
  intros alloc H0 a p tree bs rest h v fi Hinc Hsame Hvc Ef.
  destruct (adequate_same alloc a p tree bs rest true (WLen h v) Hinc Hsame Hvc) as (ws' & fi' & Ed' & Hrun).
  unfold fin_is in Ef. rewrite Ed' in Ef. apply fin_eqb_eq in Ef. subst fi'.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx Hn) as (lo & n & Hc & Hsays).
  exists lo, n. split; [exact Hc |].
  cbn [says] in Hsays. destruct Hsays as (q & y & Hq & _ & Hins).
  intros _ z Hz. right. right. cbn [snd placed].
  exists q, y. split; [exact Hq |]. intros Hfit.
  destruct (Hins Hfit) as [En | [H1 H2]]; lia.
Qed.

(* What is said of a function whose writes are named with their places (`J`).
   `P`: bytes as in `keeps_others` that are, besides, in the place of no
   write when that write is come to. *)
Definition keeps_but_placed (alloc H0 : Z) (tree : list node) (J : list pcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c, In c J -> forall y, In (fst (fst c), y) tr -> forall z, P z -> ~ placed tr (snd c) y z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_placed : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_p alloc H0 tree) J ->
  keeps_but_placed alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow Hpl.
  apply (kept uo bo O P (cmem s) Hcalls fuel tree s tr o Hr (fun x _ => eq_refl)).
  intros q i y Hi Hy lo n Ew x Hx Hin.
  unfold covered in Hcov. rewrite forallb_forall in Hcov. specialize (Hcov (q, i) Hi). cbn [fst snd] in Hcov.
  rewrite (wrange_writer i (cstk y) (lo, n) Ew) in Hcov.
  unfold named in Hcov. destruct (last_of i) as [fi|] eqn:El; [| discriminate Hcov].
  apply existsb_exists in Hcov. destruct Hcov as ([q' fi'] & Hc & Eq). cbn [fst snd] in Eq.
  apply andb_prop in Eq. destruct Eq as [Eq Ef]. apply Nat.eqb_eq in Eq. apply fin_eqb_eq in Ef. subst q' fi'.
  apply in_map_iff in Hc. destruct Hc as ([[q' fi'] pl] & E & Hc). cbn [fst] in E.
  injection E as E1 E2. subst q' fi'.
  rewrite Forall_forall in HJ. pose proof (HJ (q, fi, pl) Hc) as Hj. unfold judged_p in Hj. cbn [fst snd] in Hj.
  destruct (wrange_crange i fi (cstk y) lo n El Ew) as [Hn Hc'].
  destruct (Hj uo bo O fuel s tr o Hr y Hy Hn) as (lo' & n' & Hc'' & Hsafe).
  rewrite Hc' in Hc''. injection Hc'' as <- <-.
  destruct (Hsafe Hsp x Hin) as [Hf | [Hl | Hh]].
  - exact (Hfresh x Hx Hf).
  - specialize (Hlow x Hx). lia.
  - exact (Hpl (q, fi, pl) Hc y Hy x Hx Hh).
Qed.

Print Assumptions writes_kept_placed.

(* ══ IN TERMS OF WHAT THE FUNCTION WAS HANDED ══════════════════════════ *)

Definition place_local (pl : place) : option (option Z) :=
  match pl with
  | PNone => Some None
  | PHead b => match base_local b with Some l => Some (Some l) | None => None end
  | PPay h => Some (Some h)
  end.

(* Every local a place names is one the tree never assigns. *)
Definition given_only (tree : list node) (J : list pcert) : bool :=
  forallb (fun c => match place_local (snd c) with
                    | Some (Some l) => never_set tree l
                    | Some None => true
                    | None => false
                    end) J.

(* `placed` reads only the named local of the state. *)
Lemma placed_same_local : forall tr pl l x y z,
  place_local pl = Some (Some l) -> cloc x l = cloc y l -> placed tr pl x z -> placed tr pl y z.
Proof.
  intros tr pl l x y z Ep El H. destruct pl as [| b | h]; cbn [place_local] in Ep.
  - discriminate Ep.
  - destruct (base_local b) as [l'|] eqn:Eb; [| discriminate Ep]. injection Ep as ->.
    cbn [placed] in *. exact (held_same_local b l x y z Eb El H).
  - injection Ep as ->. cbn [placed] in *. rewrite <- El. exact H.
Qed.

(* `P`: bytes as in `keeps_others` that are, besides, in the place of no
   write BY THE STATE THE FUNCTION WAS ENTERED IN (`s`): not among the twelve
   at an address a named local held then, and at no state of the run in the
   payload the header at such an address declares. *)
Definition keeps_but_given (alloc H0 : Z) (tree : list node) (J : list pcert) : Prop :=
  forall uo bo O fuel s tr o (P : Z -> Prop),
    run uo bo O fuel tree s = (tr, o) ->
    (forall k x, P x -> omem O k x = cmem s x) ->
    in_space O alloc tree tr ->
    (forall x, P x -> ~ in_fresh O alloc tree tr x) ->
    (forall x, P x -> H0 <= x) ->
    (forall c, In c J -> forall z, P z -> ~ placed tr (snd c) s z) ->
    (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
    /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem writes_kept_given : forall alloc H0 tree J,
  covered tree (map fst J) = true ->
  Forall (judged_p alloc H0 tree) J ->
  given_only tree J = true ->
  keeps_but_given alloc H0 tree J.
Proof.
  intros alloc H0 tree J Hcov HJ Ha uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow Hpl.
  apply (writes_kept_placed alloc H0 tree J Hcov HJ uo bo O fuel s tr o P Hr Hcalls Hsp Hfresh Hlow).
  intros c Hc y Hy z Hz Hh.
  unfold given_only in Ha. rewrite forallb_forall in Ha. specialize (Ha c Hc).
  destruct (place_local (snd c)) as [[l|]|] eqn:El; [| | discriminate Ha].
  - destruct (local_kept uo bo O fuel tree s tr o l Hr Ha) as [Hk _].
    apply (Hpl c Hc z Hz).
    exact (placed_same_local tr (snd c) l y s z El (Hk _ y Hy) Hh).
  - destruct (snd c) as [| b | h]; cbn [place_local] in El.
    + exact Hh.
    + destruct (base_local b); discriminate El.
    + discriminate El.
Qed.

Print Assumptions writes_kept_given.

Definition function_keeps_given (wasm : list Z) (f alloc : Z) (J : list pcert) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ exists tree, module_tree wasm f = Some tree /\ keeps_but_given alloc H0 tree J.

Theorem function_keeps_given_intro : forall wasm types imps funcs f body tree alloc H0 J,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  tree_of types imps funcs body = Some tree ->
  incb (poss tree) = true ->
  covered tree (map fst J) = true ->
  Forall (judged_p alloc H0 tree) J ->
  given_only tree J = true ->
  function_keeps_given wasm f alloc J.
Proof.
  intros wasm types imps funcs f body tree alloc H0 J H1 Hh Hm Hb Ht Hi Hc HJ Ha.
  split; [exact H1 |]. exists H0. split; [exact Hh |]. exists tree. split.
  - exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hi).
  - exact (writes_kept_given alloc H0 tree J Hc HJ Ha).
Qed.

Print Assumptions function_keeps_given_intro.
