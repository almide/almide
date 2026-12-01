(* Probe, not a gate: what a release routine of the family HANDS ON, as an
   object.

   StructuralDrop.v reads every per-type release routine as

     release_body f tail  =  the five statements of `$dec_flat`, with
                             `tail ++ [call f block]` under the last test

   and says of the last reference only that a QUIET tail changes memory through
   the calls it makes. It does not say WHICH calls. This file does:

     `layout_of tail`   the tail read as a list of ITEMS, when it is one:
                          IField off k        the word at block+off, to routine k
                          ICase toff tag fs   when the word at block+toff is tag:
                                              each (off, k) of fs, as IField
                          IElems st fs        at every place from block+12,
                                              st apart, below block+12+the
                                              word at block+4: each (off, k)
                                              of fs, the word at place+off to
                                              routine k
                          ISide g k           when global g is not 0: the
                                              clearing of the side entry, by k
     `handed_on L m`    memory after those calls, IN THAT ORDER, each word read
                        from memory as the calls before it left it
     `release_unique_layout`
                        on the last reference, a run of the body that ends ends
                        normally with memory

                          callsem f block (handed_on L (memory with the count 0))

                        nothing else is written, nothing else is called.
     `release_layout`   the layout of a body's bytes (with StructuralDrop.v's
                        `release_ok`: the body is of the family)
     `recorded_all`     per function of a module: is its layout the one the
                        emitter RECORDED for that function (the anchor file's
                        `droplayouts` line)
     `layouts_all`      per function of a MODULE'S OWN BYTES: its layout, and
                        whether every routine the layout hands a word to takes
                        one value and leaves none by the module's own type,
                        import and function sections (`callees_ok`; the
                        clearing of a side entry takes two and leaves one)

   So the last reference's case has a specification, and the layout is a value
   the kernel computes from the body's bytes: it can be printed and compared.

   NOT SAID here: that the layout is the one the block's TYPE has. The emitter
   builds each routine from a list of (offset, routine) of its own and records
   that list (`recorded_all` compares the body with it); the list itself comes
   from the emitter's type table and is compared with nothing. Nor what the
   routines called do (`callsem`), nor that the words handed on are blocks.
   Arithmetic is over Z, as in StructuralDrop.v. *)

From AlmideTrust Require Import GuardSigs GuardModule.
From AlmideTrust Require Import RuntimeModel StructuralShipped StructuralDrop StructuralDropClosed.
From Stdlib Require Import ZArith List Bool Lia.
Import ListNotations.
Open Scope Z_scope.

Inductive item : Type :=
  | IField (off k : Z)
  | ICase (toff tag : Z) (fs : list (Z * Z))
  | IElems (stride : Z) (fs : list (Z * Z))
  | ISide (g k : Z).

(* ══ READING A TAIL ═════════════════════════════════════════════════════ *)

Fixpoint fields_of (l : list dstmt) : option (list (Z * Z)) :=
  match l with
  | [] => Some []
  | DCall k (XLoad XBlk off) :: r =>
      match fields_of r with
      | Some fs => Some ((off, k) :: fs)
      | None => None
      end
  | _ => None
  end.

(* A loop's body: words read at the cursor handed on, then the cursor moved. *)
Fixpoint cur_fields (l : list dstmt) : option (list (Z * Z) * Z) :=
  match l with
  | [DSetCur (XAdd XCur (XC st))] => Some ([], st)
  | DCall k (XLoad XCur off) :: r =>
      match cur_fields r with
      | Some (fs, st) => Some ((off, k) :: fs, st)
      | None => None
      end
  | _ => None
  end.

(* One item off the front, and what is left. *)
Definition head_item (l : list dstmt) : option (item * list dstmt) :=
  match l with
  | DCall k (XLoad XBlk off) :: r => Some (IField off k, r)
  | DIf (XEq (XLoad XBlk toff) (XC tag)) b :: r =>
      match fields_of b with
      | Some fs => Some (ICase toff tag fs, r)
      | None => None
      end
  | DSetCur (XAdd XBlk (XC 12)) :: DSetEnd (XAdd XCur (XLoad XBlk 4))
      :: DWhile (XGeU XCur XEnd) b :: r =>
      match cur_fields b with
      | Some (fs, st) => if 0 <? st then Some (IElems st fs, r) else None
      | None => None
      end
  | DSide g k :: r => Some (ISide g k, r)
  | _ => None
  end.

Fixpoint layout_go (fuel : nat) (l : list dstmt) : option (list item) :=
  match fuel with
  | O => None
  | S f =>
      match l with
      | [] => Some []
      | _ :: _ =>
          match head_item l with
          | Some (i, r) =>
              match layout_go f r with
              | Some L => Some (i :: L)
              | None => None
              end
          | None => None
          end
      end
  end.

Definition layout_of (l : list dstmt) : option (list item) := layout_go (S (length l)) l.

(* The four ways a list can begin with an item. *)
Lemma head_item_inv : forall l i r,
  head_item l = Some (i, r) ->
  (exists k off, l = DCall k (XLoad XBlk off) :: r /\ i = IField off k)
  \/ (exists toff tag b fs,
        l = DIf (XEq (XLoad XBlk toff) (XC tag)) b :: r /\ fields_of b = Some fs /\ i = ICase toff tag fs)
  \/ (exists b fs st,
        l = DSetCur (XAdd XBlk (XC 12)) :: DSetEnd (XAdd XCur (XLoad XBlk 4))
              :: DWhile (XGeU XCur XEnd) b :: r
        /\ cur_fields b = Some (fs, st) /\ 0 < st /\ i = IElems st fs)
  \/ (exists g k, l = DSide g k :: r /\ i = ISide g k).
Proof.
  intros l i r H. unfold head_item in H.
  repeat match type of H with
         | match ?x with _ => _ end = Some _ => destruct x eqn:?; try discriminate H
         end;
    inversion H; subst.
  all: try (left; do 2 eexists; split; reflexivity).
  all: try (right; left; do 4 eexists; split; [reflexivity | split; [eassumption | reflexivity]]).
  all: try (right; right; left; do 3 eexists; split; [reflexivity | split; [eassumption | split; [apply Z.ltb_lt; assumption | reflexivity]]]).
  all: try (right; right; right; do 2 eexists; split; reflexivity).
Qed.

(* ══ WHAT AN ITEM DOES ══════════════════════════════════════════════════ *)

Section Sem.

Variables blk floor : Z.
Variable callsem : Z -> Z -> Mem -> Mem.
Variable glob : Z -> Z.
Variable sidesem : Z -> Z -> Mem -> Mem.

Notation drun := (drun blk floor callsem glob sidesem).

(* The words at `c + off`, each handed to its routine, in order. *)
Fixpoint hand_at (c : Z) (fs : list (Z * Z)) (m : Mem) : Mem :=
  match fs with
  | [] => m
  | (off, k) :: r => hand_at c r (callsem k (m (c + off)) m)
  end.

Definition hand_fields (fs : list (Z * Z)) (m : Mem) : Mem := hand_at blk fs m.

(* `n` places from `c`, `st` apart: the fields of each handed on. *)
Fixpoint hand_elems (st : Z) (fs : list (Z * Z)) (n : nat) (c : Z) (m : Mem) : Mem :=
  match n with
  | O => m
  | S n' => hand_elems st fs n' (c + st) (hand_at c fs m)
  end.

(* How many places `st` apart lie below `len` bytes on. *)
Definition elems_count (st len : Z) : nat := Z.to_nat ((len + st - 1) / st).

Definition item_sem (i : item) (m : Mem) : Mem :=
  match i with
  | IField off k => callsem k (m (blk + off)) m
  | ICase toff tag fs => if m (blk + toff) =? tag then hand_fields fs m else m
  | IElems st fs => hand_elems st fs (elems_count st (m (blk + 4))) (blk + 12) m
  | ISide g k => if glob g =? 0 then m else sidesem k blk m
  end.

Fixpoint handed_on (L : list item) (m : Mem) : Mem :=
  match L with
  | [] => m
  | i :: r => handed_on r (item_sem i m)
  end.

(* ── the fields under a test ── *)

Lemma fields_run : forall b fs n s o s',
  fields_of b = Some fs ->
  drun n b s = Some (o, s') ->
  o = ONorm /\ dtmp s' = dtmp s /\ dcur s' = dcur s /\ dend s' = dend s
  /\ dmem s' = hand_fields fs (dmem s).
Proof.
  unfold hand_fields.
  induction b as [ | st r IH ]; intros fs n s o s' F R.
  - cbn in F. inversion F; subst. destruct n as [ | n ]; [ discriminate R | ].
    cbn [drun StructuralDrop.drun] in R. inversion R; subst. cbn [hand_at]. repeat split.
  - cbn [fields_of] in F.
    destruct st; try discriminate F. destruct arg; try discriminate F. destruct arg; try discriminate F.
    destruct (fields_of r) as [ fs' | ] eqn:Fr; [ | discriminate F ]. inversion F; subst.
    destruct n as [ | n ]; [ discriminate R | ].
    cbn [StructuralDrop.drun xev] in R.
    destruct (IH fs' n _ o s' eq_refl R) as [A [B [C [D E]]]]. cbn [dtmp dcur dend dmem] in *.
    cbn [hand_at]. repeat split; assumption.
Qed.

(* ── the loop over the elements ── *)

Lemma count_step : forall st d, 0 < st -> 0 < d -> elems_count st d = S (elems_count st (d - st)).
Proof.
  intros st d Hs H. unfold elems_count.
  replace (d + st - 1) with (d - st + st - 1 + 1 * st) by lia. rewrite Z.div_add by lia.
  assert (0 <= (d - st + st - 1) / st) by (apply Z.div_pos; lia).
  rewrite Z2Nat.inj_add by lia. change (Z.to_nat 1) with 1%nat. lia.
Qed.

Lemma count_done : forall st d, 0 < st -> d <= 0 -> elems_count st d = O.
Proof.
  intros st d Hs H. unfold elems_count.
  assert ((d + st - 1) / st < 1) by (apply Z.div_lt_upper_bound; lia).
  destruct ((d + st - 1) / st) eqn:E; try reflexivity. lia.
Qed.

(* The two ways a loop's body can begin. *)
Lemma cur_fields_inv : forall l fs st,
  cur_fields l = Some (fs, st) ->
  (l = [DSetCur (XAdd XCur (XC st))] /\ fs = [])
  \/ (exists k off r fs',
        l = DCall k (XLoad XCur off) :: r /\ cur_fields r = Some (fs', st) /\ fs = (off, k) :: fs').
Proof.
  intros l fs st H. destruct l as [ | x r ]; [ discriminate H | ]. cbn [cur_fields] in H.
  repeat match type of H with
         | match ?y with _ => _ end = Some _ => destruct y eqn:?; try discriminate H
         end;
    inversion H; subst.
  all: try (left; split; reflexivity).
  all: try (right; do 4 eexists; split; [reflexivity | split; [eassumption | reflexivity]]).
Qed.

(* One round of a loop's body. *)
Lemma elem_body : forall b fs st n s ob sb,
  cur_fields b = Some (fs, st) ->
  drun n b s = Some (ob, sb) ->
  ob = ONorm /\ sb = mkDS (dtmp s) (dcur s + st) (dend s) (hand_at (dcur s) fs (dmem s)).
Proof.
  induction b as [ | x r IH ]; intros fs st n s ob sb F R; [ discriminate F | ].
  destruct (cur_fields_inv _ _ _ F) as [[E ->] | [k [off [r' [fs' [E [F' ->]]]]]]].
  - inversion E; subst.
    destruct n as [ | n ]; [ discriminate R | ]. cbn [StructuralDrop.drun xev] in R.
    destruct n as [ | n ]; [ discriminate R | ]. cbn [StructuralDrop.drun] in R.
    inversion R; subst. cbn [hand_at]. split; reflexivity.
  - inversion E; subst.
    destruct n as [ | n ]; [ discriminate R | ]. cbn [StructuralDrop.drun xev] in R.
    destruct (IH fs' st n _ ob sb F' R) as [A B]. cbn [dtmp dcur dend dmem] in B.
    split; [ exact A | ]. cbn [hand_at]. exact B.
Qed.

Lemma elems_loop : forall n b fs st rest s o s',
  cur_fields b = Some (fs, st) -> 0 < st ->
  drun n (DWhile (XGeU XCur XEnd) b :: rest) s = Some (o, s') ->
  exists n' s1,
    dtmp s1 = dtmp s
    /\ dmem s1 = hand_elems st fs (elems_count st (dend s - dcur s)) (dcur s) (dmem s)
    /\ drun n' rest s1 = Some (o, s').
Proof.
  induction n as [ | n IH ]; intros b fs st rest s o s' F Hs R; [ discriminate R | ].
  cbn [StructuralDrop.drun xev] in R.
  destruct (Z.geb_spec (dcur s) (dend s)) as [G | G].
  - (* the cursor is at the end *)
    change (1 =? 0) with false in R. cbv iota in R.
    exists n, s. rewrite (count_done st (dend s - dcur s)) by lia. cbn [hand_elems].
    split; [ reflexivity | split; [ reflexivity | exact R ] ].
  - change (0 =? 0) with true in R. cbv iota in R.
    destruct (drun n b s) as [[ob sb] | ] eqn:Eb; [ | discriminate R ].
    destruct (elem_body b fs st n s ob sb F Eb) as [-> ->].
    destruct (IH b fs st rest _ o s' F Hs R) as [n' [s1 [A [B C]]]]. cbn [dtmp dcur dend dmem] in A, B.
    exists n', s1. split; [ exact A | split; [ | exact C ] ].
    rewrite (count_step st (dend s - dcur s)) by lia. cbn [hand_elems].
    replace (dend s - dcur s - st) with (dend s - (dcur s + st)) by lia. exact B.
Qed.

(* ── one item, and then what follows ── *)

Lemma head_item_run : forall l i r,
  head_item l = Some (i, r) ->
  forall rest n s o s',
  drun n (l ++ rest) s = Some (o, s') ->
  exists n' s1, dtmp s1 = dtmp s /\ dmem s1 = item_sem i (dmem s) /\ drun n' (r ++ rest) s1 = Some (o, s').
Proof.
  intros l i r H rest n s o s' R.
  destruct (head_item_inv l i r H) as [[k [off [-> ->]]] | [[toff [tag [b [fs [-> [F ->]]]]]] | [[b [fs [st [-> [F [Hs ->]]]]]] | [g [k [-> ->]]]]]].
  - (* a field *)
    destruct n as [ | n ]; [ discriminate R | ]. cbn [app StructuralDrop.drun xev] in R.
    eexists n, _. split; [ | split; [ | exact R ] ]; reflexivity.
  - (* fields under a test of the tag *)
    destruct n as [ | n ]; [ discriminate R | ]. cbn [app StructuralDrop.drun xev] in R.
    cbn [item_sem].
    destruct (dmem s (blk + toff) =? tag).
    + change (1 =? 0) with false in R. cbv iota in R.
      destruct (drun n b s) as [[ob sb] | ] eqn:E; [ | discriminate R ].
      destruct (fields_run b fs n s ob sb F E) as [A [B [C [D M]]]]. subst ob.
      exists n, sb. split; [ exact B | split; [ exact M | exact R ] ].
    + change (0 =? 0) with true in R. cbv iota in R.
      exists n, s. split; [ reflexivity | split; [ reflexivity | exact R ] ].
  - (* the elements *)
    destruct n as [ | n ]; [ discriminate R | ]. cbn [app StructuralDrop.drun xev] in R.
    destruct n as [ | n ]; [ discriminate R | ]. cbn [StructuralDrop.drun xev] in R.
    cbn [dtmp dcur dend dmem] in R.
    destruct (elems_loop n b fs st (r ++ rest) _ o s' F Hs R) as [n' [s1 [A [B C]]]]. cbn [dtmp dcur dend dmem] in A, B.
    exists n', s1. split; [ exact A | split; [ | exact C ] ].
    cbn [item_sem]. rewrite B. f_equal. f_equal. lia.
  - (* a side entry *)
    destruct n as [ | n ]; [ discriminate R | ]. cbn [app StructuralDrop.drun] in R.
    cbn [item_sem]. destruct (glob g =? 0).
    + exists n, s. split; [ reflexivity | split; [ reflexivity | exact R ] ].
    + eexists n, _. split; [ | split; [ | exact R ] ]; reflexivity.
Qed.

Lemma layout_run : forall fuel tail L rest n s o s',
  layout_go fuel tail = Some L ->
  drun n (tail ++ rest) s = Some (o, s') ->
  exists n' s1, dtmp s1 = dtmp s /\ dmem s1 = handed_on L (dmem s) /\ drun n' rest s1 = Some (o, s').
Proof.
  induction fuel as [ | fuel IH ]; intros tail L rest n s o s' G R; [ discriminate G | ].
  cbn [layout_go] in G. destruct tail as [ | st tl ].
  - inversion G; subst. exists n, s. cbn [handed_on app] in *. repeat split. exact R.
  - destruct (head_item (st :: tl)) as [[i r] | ] eqn:Hd; [ | discriminate G ].
    destruct (layout_go fuel r) as [ L' | ] eqn:Gr; [ | discriminate G ]. inversion G; subst.
    destruct (head_item_run _ _ _ Hd rest n s o s' R) as [n1 [s1 [A1 [B1 C1]]]].
    destruct (IH r L' rest n1 s1 o s' Gr C1) as [n2 [s2 [A2 [B2 C2]]]].
    exists n2, s2. split; [ congruence | split; [ | exact C2 ] ].
    cbn [handed_on]. rewrite B2, B1. reflexivity.
Qed.

(* The last reference of a body whose tail is a layout: the count 0 is
   written, the layout's words are handed on in order, and the block goes to
   `f`. Nothing else. *)
Theorem release_unique_layout : forall f tail L n s o s',
  floor <= blk -> dmem s blk = 1 ->
  layout_of tail = Some L ->
  StructuralDrop.drun blk floor callsem glob sidesem (S (S (S (S (S n))))) (release_body f tail) s = Some (o, s') ->
  o = ONorm /\ dmem s' = callsem f blk (handed_on L (upd (dmem s) blk 0)).
Proof.
  intros f tail L n s o s' H R G E.
  rewrite (release_unique blk floor callsem glob sidesem f tail n s H R) in E.
  destruct (layout_run _ tail L [DFree f] n _ o s' G E) as [n' [s1 [A [B C]]]]. cbn [dmem] in B.
  destruct n' as [ | n' ]; [ discriminate C | ]. cbn [StructuralDrop.drun] in C.
  destruct n' as [ | n' ]; [ discriminate C | ]. cbn [StructuralDrop.drun] in C.
  inversion C; subst. cbn [dmem]. split; [ reflexivity | rewrite B; reflexivity ].
Qed.

End Sem.

Print Assumptions release_unique_layout.

(* ══ OF A BODY'S BYTES ══════════════════════════════════════════════════ *)

(* Every routine an item hands a word to. *)
Definition item_callees (i : item) : list Z :=
  match i with
  | IField _ k => [k]
  | ICase _ _ fs => map snd fs
  | IElems _ fs => map snd fs
  | ISide _ k => [k]
  end.

Definition layout_callees (L : list item) : list Z := flat_map item_callees L.

(* The layout of a body of the family: its bytes decode to
   `release_body free_ix tail` (StructuralDrop.v's `release_ok`) and the tail
   reads as a layout. *)
Definition release_layout (free_ix exit_ix g : Z) (bs : list Z) : option (list item) :=
  if release_ok free_ix exit_ix g bs then
    match release_verdict free_ix exit_ix bs with
    | Some (tail, _, _) => layout_of tail
    | None => None
    end
  else None.

Theorem release_layout_sound : forall free_ix exit_ix g bs L,
  release_layout free_ix exit_ix g bs = Some L ->
  exists tail ro,
    ddecode_bytes bs = Some (release_body free_ix tail, ro)
    /\ layout_of tail = Some L
    /\ d_floor ro = [g]
    /\ StructuralShipped.all_are exit_ix (d_exit ro) = true.
Proof.
  intros free_ix exit_ix g bs L H. unfold release_layout in H.
  destruct (release_ok free_ix exit_ix g bs) eqn:Ok; [ | discriminate H ].
  destruct (release_ok_sound free_ix exit_ix g bs Ok) as [tail [ro [D [Q [Hd [G X]]]]]].
  unfold release_verdict in H. rewrite D in H.
  assert (I : release_inner (release_body free_ix tail) = Some (tail ++ [DFree free_ix])) by reflexivity.
  rewrite I in H.
  assert (Sp : split_last (tail ++ [DFree free_ix]) = Some (tail, DFree free_ix)).
  { clear. induction tail as [ | x r IH ]; [ reflexivity | ].
    change ((x :: r) ++ [DFree free_ix]) with (x :: (r ++ [DFree free_ix])).
    cbn [split_last]. destruct (r ++ [DFree free_ix]) as [ | y r' ] eqn:E.
    - destruct r; discriminate E.
    - rewrite IH. reflexivity. }
  rewrite Sp in H.
  exists tail, ro. split; [ exact D | split; [ exact H | split; [ exact G | exact X ] ] ].
Qed.

Print Assumptions release_layout_sound.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════ *)

Example one_field_layout : release_layout 9 1 3 one_field = Some [IField 12 18].
Proof. reflexivity. Qed.

Example one_case_layout : release_layout 9 1 3 one_case = Some [ICase 12 1 [(20, 18)]].
Proof. reflexivity. Qed.

Example elements_layout : release_layout 9 1 3 elements = Some [IElems 4 [(0, 18)]].
Proof. reflexivity. Qed.

Example map_spine_layout : release_layout 9 1 3 map_spine = Some [ISide 5 30].
Proof. reflexivity. Qed.

(* ══ OF A MODULE'S OWN FUNCTION ═════════════════════════════════════════ *)

(* What each routine of the layout is called with and leaves: one value and
   none; the clearing of a side entry, two and one (its result is dropped). *)
Definition item_sigs (i : item) : list (Z * (nat * bool)) :=
  match i with
  | IField _ k => [(k, (1%nat, false))]
  | ICase _ _ fs => map (fun ok => (snd ok, (1%nat, false))) fs
  | IElems _ fs => map (fun ok => (snd ok, (1%nat, false))) fs
  | ISide _ k => [(k, (2%nat, true))]
  end.

Definition layout_sigs (L : list item) : list (Z * (nat * bool)) := flat_map item_sigs L.

(* By the module's own type, import and function sections. *)
Definition callees_ok (wasm : list Z) (L : list item) : bool :=
  let ss := sections_of wasm in
  sigs_ok (section_of 1 ss) (section_of 2 ss) (section_of 3 ss) (layout_sigs L).

(* A layout as numbers, to be printed:
   1 off k | 2 toff tag n (off k)* | 3 stride n (off k)* | 4 g k. *)
Definition item_code (i : item) : list Z :=
  match i with
  | IField off k => [1; off; k]
  | ICase toff tag fs => [2; toff; tag; Z.of_nat (length fs)] ++ flat_map (fun ok => [fst ok; snd ok]) fs
  | IElems st fs => [3; st; Z.of_nat (length fs)] ++ flat_map (fun ok => [fst ok; snd ok]) fs
  | ISide g k => [4; g; k]
  end.

Definition layout_code (L : list item) : list Z := flat_map item_code L.

(* Per function asked about: 0 no layout (not of the family, or a tail that is
   not a list of items); 1 a layout whose callees have those types; 2 a layout
   with a callee of another type. With the layout as numbers. *)
Definition layouts_all (wasm : list Z) (fr ex g : Z) (fs : list Z) : list (Z * Z * list Z) :=
  let c := code_of (sections_of wasm) in
  map (fun f => match body_at c f with
                | Some bs => match release_layout fr ex g bs with
                             | Some L => (f, if callees_ok wasm L then 1 else 2, layout_code L)
                             | None => (f, 0, [])
                             end
                | None => (f, 0, [])
                end) fs.

Theorem layouts_all_sound : forall wasm fr ex g fs f code,
  In (f, 1, code) (layouts_all wasm fr ex g fs) ->
  exists bs tail ro L,
    body_of wasm f = Some bs
    /\ ddecode_bytes bs = Some (release_body fr tail, ro)
    /\ layout_of tail = Some L
    /\ layout_code L = code
    /\ callees_ok wasm L = true
    /\ d_floor ro = [g]
    /\ all_are ex (d_exit ro) = true.
Proof.
  intros wasm fr ex g fs f code H. unfold layouts_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as [f' [E _]]. unfold body_of.
  destruct (body_at (code_of (sections_of wasm)) f') as [bs | ] eqn:B; [ | discriminate E ].
  destruct (release_layout fr ex g bs) as [L | ] eqn:RL; [ | discriminate E ].
  destruct (callees_ok wasm L) eqn:C; [ | discriminate E ].
  injection E as E1 E2. subst f' code.
  destruct (release_layout_sound fr ex g bs L RL) as [tail [ro [D [Ly [G X]]]]].
  rewrite B. exists bs, tail, ro, L. repeat split; assumption.
Qed.

Print Assumptions layouts_all_sound.

(* ══ AGAINST THE EMITTER'S OWN RECORD ═══════════════════════════════════

   The emitter builds each release routine from a list of its own -- per
   type, which word goes to which routine (crates/almide-wasm/src/rc_shape.rs
   `shape_slots`; runtime_alloc.rs `emit_drop_shape`, `emit_drop_list`,
   `emit_drop_entries`, `emit_drop_map_spine`) -- and writes that list on the
   anchor file's `droplayouts` line, per shipped function index, as numbers:

     1 off k | 2 tag-offset tag n (off k)* | 3 stride n (off k)* | 4 g k

   (`layout_code`: the clearing of a side entry with the global it is done
   under, as that global ships). Here the layout the kernel reads from the
   BODY is compared with the record's for the same function, and the routines
   it hands words to are held to their types in the same answer.

   What a 1 below says: the body does, at its last reference, what the
   emitter recorded it built -- the body's emitter (the instructions written
   from the list) is not trusted for it. What it does NOT say: that the
   record is right for the block's TYPE (the list comes from the same type
   table the body was built from). *)

Definition layout_rec (L : list item) : list Z := layout_code L.

Fixpoint zs_eqb (a b : list Z) : bool :=
  match a, b with
  | [], [] => true
  | x :: r, y :: r' => (x =? y) && zs_eqb r r'
  | _, _ => false
  end.

Lemma zs_eqb_eq : forall a b, zs_eqb a b = true -> a = b.
Proof.
  induction a as [ | x r IH ]; intros [ | y r' ] H; try discriminate H; [ reflexivity | ].
  cbn [zs_eqb] in H. apply andb_prop in H. destruct H as [E H]. apply Z.eqb_eq in E. subst y.
  rewrite (IH r' H). reflexivity.
Qed.

Fixpoint rec_of (R : list (Z * list Z)) (f : Z) : option (list Z) :=
  match R with
  | [] => None
  | (g, r) :: rest => if g =? f then Some r else rec_of rest f
  end.

(* Per function asked about: 1 its layout is the record's AND every routine it
   hands a word to has the type it must (`callees_ok`); 4 its layout is the
   record's and a routine in it has another type; 2 it has a layout and the
   record names another; 3 it has a layout and the record has none for it;
   0 it has no layout. *)
Definition recorded_all (wasm : list Z) (fr ex g : Z) (R : list (Z * list Z)) (fs : list Z) : list (Z * Z) :=
  let c := code_of (sections_of wasm) in
  map (fun f => (f, match body_at c f with
                    | Some bs => match release_layout fr ex g bs with
                                 | Some L => match rec_of R f with
                                             | Some r => if zs_eqb (layout_rec L) r
                                                         then (if callees_ok wasm L then 1 else 4)
                                                         else 2
                                             | None => 3
                                             end
                                 | None => 0
                                 end
                    | None => 0
                    end)) fs.

Theorem recorded_all_sound : forall wasm fr ex g R fs f,
  In (f, 1) (recorded_all wasm fr ex g R fs) ->
  exists bs tail ro L,
    body_of wasm f = Some bs
    /\ ddecode_bytes bs = Some (release_body fr tail, ro)
    /\ layout_of tail = Some L
    /\ rec_of R f = Some (layout_rec L)
    /\ callees_ok wasm L = true
    /\ d_floor ro = [g]
    /\ all_are ex (d_exit ro) = true.
Proof.
  intros wasm fr ex g R fs f H. unfold recorded_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as [f' [E _]]. unfold body_of.
  destruct (body_at (code_of (sections_of wasm)) f') as [bs | ] eqn:B; [ | discriminate E ].
  destruct (release_layout fr ex g bs) as [L | ] eqn:RL; [ | discriminate E ].
  destruct (rec_of R f') as [r | ] eqn:Rf; [ | discriminate E ].
  destruct (zs_eqb (layout_rec L) r) eqn:Q; [ | discriminate E ].
  destruct (callees_ok wasm L) eqn:C; [ | discriminate E ].
  injection E as E1. subst f'. apply zs_eqb_eq in Q. subst r.
  destruct (release_layout_sound fr ex g bs L RL) as [tail [ro [D [Ly [G X]]]]].
  rewrite B. exists bs, tail, ro, L. repeat split; assumption.
Qed.

Print Assumptions recorded_all_sound.

(* The example module has two functions and calls an eighteenth: its layout
   is the record's, and the routine it names has no type there (4, not 1). *)
Example the_record_s_layout :
  recorded_all one_field_module 9 1 3 [(1, [1; 12; 18]); (0, [3; 4; 1; 0; 18])] [1; 0; 2]
  = [(1, 4); (0, 0); (2, 0)].
Proof. reflexivity. Qed.

(* A record that names another routine, another offset, or nothing. *)
Example another_record :
  (recorded_all one_field_module 9 1 3 [(1, [1; 12; 17])] [1],
   recorded_all one_field_module 9 1 3 [(1, [1; 16; 18])] [1],
   recorded_all one_field_module 9 1 3 [] [1])
  = ([(1, 2)], [(1, 2)], [(1, 3)]).
Proof. reflexivity. Qed.

Example asked_of_the_module_s_layout :
  layouts_all one_field_module 9 1 3 [1; 0] = [(1, 2, [1; 12; 18]); (0, 0, [])].
Proof. reflexivity. Qed.
