(* Almide trust spine — the routines in ANY order, any number of times, from
   the module's start: the heap stays in the invariant, and every object
   still in the list is what the last step that touched it said of it (a
   step may take an object out of the list, or leave it a block of which
   nothing more is said).

   GuardPartHeapSeq.v and GuardPartHeapList.v follow one table through its
   puts and one list through its pushes. Here every object at once, and the
   routines mixed:

     obj                an object: a table the routines made, at a pointer
                        with a number of keys (`OTab`); bytes they made at a
                        pointer -- a list or a string -- with the bytes it
                        holds (`OBytes`); or a STATIC string, bytes of the
                        module's data under the heap's base (`OStat`).
     obj_ok             the object is what it was made, in a live block:
                        a table -- its block live, GuardPartTreeInv.v's
                        `tab_inv` with that many keys, the table inside its
                        block; bytes -- the block live, its length word the
                        number of the bytes, the bytes inside the block, and
                        the block's bytes past its header those bytes; a
                        static string -- at or above 100 and ending at or
                        under the base, its length word and its bytes.
     world              the heap's invariant, the live blocks' counts at
                        least one, the word at address 12 zero -- THE LIST OF
                        THE BLOCKS PAST THE THIRTEEN CLASSES IS EMPTY, so no
                        walk of it hands out a block the invariant has live
                        -- and EVERY object of a list `obj_ok`.
     tab_inv_ext, obj_ext
                        `obj_ok` reads the object's own block and no other
                        byte: a memory that agrees on the block, the block
                        still live, keeps it.
     calls_from         calls of the module's own functions one after
                        another, each an answer of `mfun` -- at whatever
                        fuel and depth -- that is a state, from the memory
                        and the globals the one before ended with. A step is
                        a call of ANY function the kernel's lists answer
                        `true` for as one of five routines over one
                        allocator: the empty table; the put, on a table of
                        the list; the push and the routine that keeps room,
                        on bytes of the list; the join of two strings of the
                        list, EACH A LIVE BLOCK OR A STATIC STRING
                        (GuardPartHeapConcat.v's `readable`); the push and
                        the routine that keeps room GIVEN A STATIC LIST of
                        the list (`CFPushS`, `CFResvS`: a list of the
                        module's data, full or short of the room asked for,
                        under the floor the releasing routine tests -- the
                        answer is bytes in a block, and the static list
                        stays an object of the list); and a call of
                        the allocator itself (`CFAlloc`), whose block is
                        bytes of the list holding whatever is there -- with
                        `CFSet` below, what code that makes a list or a
                        string of its own does. A step may also
                        take a static string into the list (`CFStat`: it
                        lies under the base and its length word and bytes
                        are read from the memory; nothing is run). Each
                        step says what the list of objects
                        becomes: the object answered, and (but for the join
                        and the empty table, which change no object) every
                        object not at the pointer the call was given.
                        And a step may be CODE THAT IS NONE OF THE ROUTINES,
                        said by what it leaves: (`CFOff`) the frontier's
                        global, every global NO BODY OF THE MODULE SETS
                        (GuardPartGloModule.v's `never_sets`: of the module's
                        own execution a theorem there, `module_keeps_global`),
                        the thirteen heads and every byte from the
                        heap's base up TO THE FRONTIER as they were, and the
                        word at address 12 and every static string of the
                        list -- any other global, any other byte under the
                        base and EVERY BYTE AT OR ABOVE THE FRONTIER whatever
                        (`world_under`: a world reads its blocks, and they end
                        at or under the frontier -- the three kinds of step
                        below leave the bytes at or above the frontier free
                        too);
                        or (`CFIn`) that,
                        but for the bytes of ONE object's block that are its
                        length word and its bytes up to its capacity word --
                        the object then a live block of which nothing more
                        is said (`OBlk`), still there to be written in,
                        counted and given up; or (`CFSet`) the same of
                        bytes, with the bytes they are after (a length
                        within the capacity word, read from the memory
                        left); or (`CFCount`) the COUNT word of one object's
                        block changed and left at least one -- a reference
                        taken or given back -- every object staying what it
                        was (`world_count`: the invariant reads no count
                        word, and no table or bytes read their block's).
                        And a step may be a call of THE ROUTINE THAT GIVES A
                        BLOCK UP on an object of the list (`CFDrop`: a
                        function `dec_shape` answers `true` for): the object
                        is no object after; its block is free or stays live
                        as its count and the floor say. Or a call of THE
                        ROUTINE THAT TAKES A REFERENCE (a function
                        `inc_shape` answers `true` for, GuardPartInc.v): on
                        a live object of the list whose count is not the
                        largest a word holds (`CFInc`: the count one more,
                        every object staying), or on a pointer under the
                        floor that routine tests (`CFIncS`: nothing is
                        written).
                        AN OBJECT WITH A SECOND OWNER STAYS: the push of a
                        full list the routine does not give up -- its count
                        word not one, or the list under the floor -- leaves
                        the old list an object beside the list answered
                        (`CFPushKept`), and so does the routine that gives a
                        block up, called on an object it does not free
                        (`CFDropKept`: the count one less, the object as it
                        was). The owner that is left can go on with it.
                        And that routine called on an address UNDER ITS
                        FLOOR (`CFDropS`: static data -- a string of the
                        module's text let go) writes nothing.
                        And A BLOCK TAKEN AT THE FRONTIER BY CODE (`CFBump`:
                        what the compiler's allocation written into its
                        caller leaves -- GuardPartHeap.v's `bump_mem` at the
                        frontier, and the frontier past a block of a class):
                        the block is a live block of which nothing more is
                        said (GuardPartHeap.v's `heap_bump`).
                        THE FREE ROUTINE CALLED BY ITSELF on a live object
                        (`CFFree`, GuardPartHeapFree.v: no count is read; the
                        block is free, the object no object after).
                        THE FREE LISTS FORGOTTEN (`CFForget`: the thirteen
                        heads set to zero; the live blocks stay, and no block
                        is free).
                        THE FRONTIER MOVED ON WITH NO BLOCK MADE (`CFRaise`:
                        code that takes memory at the frontier for a use of
                        its own and sets the frontier past it; what lies
                        between is no block, and is never handed out).
                        With these A WINDOW OF THE COMPILER'S REGIONS, as the
                        compiler's source writes it, is steps in two ways.
                        FROM ITS OPENING TO JUST BEFORE ITS CLOSING: the
                        allocator called for a block (`CFAlloc`), the frontier
                        and the heads written into that block (`CFIn`), the
                        heads zeroed (`CFForget`), and then whatever the
                        window runs -- so every call of a routine inside the
                        window is a call on a heap in the invariant. AND THE
                        WHOLE WINDOW, by what it leaves: `CFAlloc`, then ONE
                        step `CFIn` for all between (the block written; the
                        heads zeroed and put back, the frontier raised and
                        rewound, the memory at or above the frontier left as
                        it will), then `CFFree` of the block.
                        BACK TO A STATE A CHAIN COMES TO (`CFBack`): code
                        that leaves the frontier's global what it is at a
                        state a chain from the same start comes to, and the
                        heads, the word at address 12 and every byte from the
                        base up to THAT frontier as they are there. ANY such
                        state: the constructor does not ask that it lies on
                        the way to the state the code started from (the
                        closing of a window goes back to one that does). The
                        objects are that state's; what was taken at or above
                        its frontier since is no block any more -- and an
                        object of that state given up since is in the list
                        again: the premise asks that every byte under that
                        frontier is what it was there, and nothing else
                        tells a block given up since from one still held.
                        THE CLOSING OF A
                        WINDOW is such a step (the heads, the word at 12 and
                        the frontier put back from the block they were kept
                        in) when nothing under that frontier is other than it
                        was at the opening -- so the first way goes on
                        through the closing: `CFAlloc`, `CFIn`, `CFForget`,
                        the window's inside, `CFBack` to the state after the
                        `CFIn`, `CFFree`.
     world_off, world_code
                        such code keeps the heap's invariant, the counts,
                        and every object at another pointer: the invariant
                        reads the heads, the free blocks' links and the live
                        blocks' capacity words, and `obj_ok` its own block
                        (GuardPartHeap.v's `heap_frame`).
     module_calls_world from a world, after any such calls: a world, of the
                        objects the calls leave.
     calls_keep_global  THE FLOOR IS ONE NUMBER: a global no body of the
                        module sets is, after any such calls, what the chain
                        started with.
     calls_push_static, calls_resv_static, calls_inc_static,
     calls_drop_static, calls_push_kept, calls_drop_kept
                        the six steps that read a floor, THEIR FLOOR READ OF
                        THE GLOBALS THE CHAIN STARTED WITH where no body sets
                        that global: the step asks the pointer under (or the
                        list not given up at) the floor's value at the start
                        -- with `floor_at_start`, a comparison of the pointer
                        with a constant of the module's bytes.
     module_start_calls_world
                        FROM THE MODULE'S START (GuardPartHeapStart.v: the
                        memory the data segments leave, the frontier global
                        as the module starts it), after any such calls: the
                        heap in the invariant and every object the calls
                        left `obj_ok`. No premise on the heap is left.

   Asked of each step: the allocator's premises when the step takes a block
   (`al_ok`: the size has a class; and, when that class's list is empty,
   the frontier does not wrap and there is room below the memory's end or
   the environment's answer to `memory.grow` is not a failure and hands back
   the memory it was come to with); of the routine that keeps room when the
   list has none, that the list's count word is one. Of a step given a
   static list: four bytes past its header under the heap's base, its length
   not more than its capacity word, that word not more than 65,524, and the
   list under the floor's global as the step finds it -- or, where no body of
   the module sets that global, as the chain started with it
   (`calls_push_static` and its fellows). And `i32.clz`.

   NOT SAID: that any code of a module IS a step of `CFBump` or `CFForget`,
   or a window (no tree is read for them: the steps say what the compiler's
   inlined allocation and its window leave, as the source of the compiler has
   them); of a window, that what it runs writes nothing under the frontier it
   was opened at but the block it keeps its state in -- that it frees,
   counts and writes no block of before the window (the compiler's own
   reasoning: it opens a window only over functions it finds touch nothing
   but what they build) -- which is what the ONE step for the whole window
   asks, and what `CFBack` asks of the closing as bytes: every byte from
   the base up to the frontier of the opening as it was then (a window that
   writes a block of before it, or counts one, and does not put it back is no
   such step, and the chain through its inside ends before its closing);
   that the module's code between two calls IS a step of one of
   the code's kinds -- `CFOff`, `CFIn`, `CFSet`, `CFCount`, `CFBump`,
   `CFForget`, `CFRaise`, `CFBack` -- (`calls_from` says what such a step leaves and takes it
   as given: that the code a module has between two calls sets no frontier,
   writes no head, no count word, no capacity word, no byte of a free block
   and no byte of a second object is no theorem here -- it is what a rule on
   every store of the module would have to say); a push on a static list
   that has ROOM (it would write into the module's data: the step asks the
   list full, which a list literal is when its capacity word is its
   length); that the floor the releasing routine tests is the heap's base
   (the step asks the static list under it); after
   a put or a call of the routine that keeps room that answered another
   pointer for an object, the old pointer is no object (its block may still
   be live, when its count was more than one: only the push has a step that
   keeps the old list, `CFPushKept`);
   a write through one pointer when a second names the same block is seen by
   every object at that pointer and by no other (objects are told apart by
   pointer, and the step drops every object at the pointer it was given);
   what a table's slots hold beyond `tab_inv`; the routines that look a key
   up or take one out; blocks past the thirteen classes. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartRot GuardPartEval
  GuardPartRepos GuardPartBal GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardFreeRun GuardAllocRun GuardPartEvalTame
  GuardPartAllocTree GuardPartAllocRuns GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap
  GuardPartGrowHeap GuardPartMNewHeap GuardPartConcatHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartGrowRuns GuardPartConcatRuns GuardPartAsks GuardPartTree GuardPartTreeBal GuardPartTreeIns
  GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut GuardPartStrictFull
  GuardPartDecEnd GuardPartStrictGrow GuardPartStrictConcat GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapPut GuardPartGloKept GuardPartHeapConcat GuardPartHeapGrow
  GuardPartHeapDrop GuardPartHeapFree GuardPartInc GuardPartHeapList GuardPartHeapSeq GuardPartHeapStart GuardPartGloModule.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE OBJECTS ═══════════════════════════════════════════════════════ *)

Inductive obj : Type :=
  | OTab (t c : Z)
  | OBytes (l : Z) (bs : list Z)
  | OStat (l : Z) (bs : list Z)
  | OBlk (p : Z).

Definition optr (o : obj) : Z := match o with OTab t _ => t | OBytes l _ => l | OStat l _ => l | OBlk q => q end.

(* In a block the allocator handed out. *)
Definition olive (o : obj) : bool := match o with OStat _ _ => false | _ => true end.

(* The pointer and the bytes of a list or a string, wherever it lies. *)
Definition obytes (o : obj) : option (Z * list Z) :=
  match o with OTab _ _ => None | OBytes l bs => Some (l, bs) | OStat l bs => Some (l, bs) | OBlk _ => None end.

Definition obj_ok (B : Z) (L : blk -> Prop) (m : Z -> Z) (o : obj) : Prop :=
  match o with
  | OTab t c => exists ct, L (u32 t, ct) /\ tab_inv c t m /\ 36 + 16 * (ms_cap m t + 1) <= bsz ct
  | OBytes l bs => exists cl, L (u32 l, cl) /\ word m (u32 l + 4) = Z.of_nat (length bs)
                     /\ 12 + Z.of_nat (length bs) <= bsz cl
                     /\ (forall i, (i < length bs)%nat -> mbyte m (u32 l + 12 + Z.of_nat i) = nth i bs 0)
  | OStat l bs => 100 <= u32 l /\ u32 l + 12 + Z.of_nat (length bs) <= B
                  /\ word m (u32 l + 4) = Z.of_nat (length bs)
                  /\ (forall i, (i < length bs)%nat -> mbyte m (u32 l + 12 + Z.of_nat i) = nth i bs 0)
  | OBlk q => exists cq, L (u32 q, cq)
  end.

Definition world (B : Z) (L : blk -> Prop) (F : Z -> list Z) (m : Z -> Z) (p : Z) (os : list obj) : Prop :=
  heap_inv B L F m p /\ counted L m /\ word m 12 = 0 /\ forall o, In o os -> obj_ok B L m o.

(* The objects not at pointer `q`. *)
Definition others (q : Z) (os : list obj) : list obj := filter (fun o => negb (u32 (optr o) =? u32 q)) os.

Lemma others_in : forall q os o, In o (others q os) -> In o os /\ u32 (optr o) <> u32 q.
Proof.
  intros q os o H. unfold others in H. apply filter_In in H. destruct H as [H1 H2]. split; [exact H1 |].
  apply negb_true_iff in H2. apply Z.eqb_neq in H2. exact H2.
Qed.

(* ── what `obj_ok` reads ── *)

Lemma tab_inv_ext : forall c t ct m m',
  tab_inv c t m -> 36 + 16 * (ms_cap m t + 1) <= bsz ct ->
  (forall a, u32 t + 4 <= a < u32 t + bsz ct -> m' a = m a) ->
  tab_inv c t m' /\ ms_cap m' t = ms_cap m t.
Proof.
  intros c t ct m m' (TT & Hc & H1 & Hfit) Hin Hsame.
  assert (W : forall a, u32 t + 4 <= a -> a + 4 <= u32 t + bsz ct -> word m' a = word m a).
  { intros a A1 A2. apply word_ext. intros x Hx. apply Hsame. lia. }
  assert (Ecap : ms_cap m' t = ms_cap m t) by (unfold ms_cap; apply W; lia).
  assert (Fl : forall i off, 0 <= i <= ms_cap m t -> 40 <= off <= 48 -> fld m' t i off = fld m t i off).
  { intros i off Hi Ho. unfold fld. rewrite (slot_lin (ms_cap m t) t i Hfit Hi). apply W; lia. }
  split; [| exact Ecap].
  split.
  - destruct TT as (T & Hh & Hperm & Z0 & Z40 & Z44 & Hcnt).
    exists T.
    assert (Hi : forall i, In i (nodes T) -> 0 <= i <= ms_cap m t).
    { intros i Hi. apply (Permutation_in _ Hperm) in Hi. apply ones_in in Hi. lia. }
    split.
    { rewrite (W (u32 t + 24)) by lia. apply (holds_ext t m m' T _); [| exact Hh].
      intros i Hin'. pose proof (Hi i Hin'). split; [apply Fl; lia |]. split; apply Fl; lia. }
    split; [exact Hperm |].
    split; [unfold zero0; rewrite Fl by lia; exact Z0 |].
    split; [rewrite Fl by lia; exact Z40 |]. split; [rewrite Fl by lia; exact Z44 |].
    rewrite (W (u32 t + 28)) by lia. exact Hcnt.
  - rewrite Ecap. split; [exact Hc |]. split; [exact H1 | exact Hfit].
Qed.

(* A table or bytes in a block read the block PAST ITS COUNT WORD (the first
   four bytes are read by neither); a static string reads its length word
   and its bytes. *)
Lemma obj_ext : forall B (L L' : blk -> Prop) m m' o,
  obj_ok B L m o ->
  (forall c, L (u32 (optr o), c) ->
     L' (u32 (optr o), c) /\ forall a, u32 (optr o) + 4 <= a < u32 (optr o) + bsz c -> m' a = m a) ->
  (forall l bs, o = OStat l bs -> forall a, u32 l + 4 <= a < u32 l + 12 + Z.of_nat (length bs) -> m' a = m a) ->
  obj_ok B L' m' o.
Proof.
  intros B L L' m m' [t c | l bs | l bs | q] Hok Hk Hs; cbn [obj_ok optr] in *.
  - destruct Hok as (ct & Hl & TInv & Hin). destruct (Hk ct Hl) as [Hl' Hsame].
    destruct (tab_inv_ext c t ct m m' TInv Hin Hsame) as [TInv' Ecap].
    exists ct. split; [exact Hl' |]. split; [exact TInv' |]. rewrite Ecap. exact Hin.
  - destruct Hok as (cl & Hl & Hlen & Hfit & Hbs). destruct (Hk cl Hl) as [Hl' Hsame].
    exists cl. split; [exact Hl' |].
    split; [rewrite <- Hlen; apply word_ext; intros x Hx; apply Hsame; lia |]. split; [exact Hfit |].
    intros i Hi. rewrite <- (Hbs i Hi). unfold mbyte. rewrite Hsame by lia. reflexivity.
  - destruct Hok as (H100 & Hend & Hlen & Hbs). pose proof (Hs l bs eq_refl) as Hsame.
    split; [exact H100 |]. split; [exact Hend |].
    split; [rewrite <- Hlen; apply word_ext; intros x Hx; apply Hsame; lia |].
    intros i Hi. rewrite <- (Hbs i Hi). unfold mbyte. rewrite Hsame by lia. reflexivity.
  - destruct Hok as (cq & Hl). exists cq. exact (proj1 (Hk cq Hl)).
Qed.

(* A static string lies under the base and off the heads: a step that
   writes no byte there but the heads leaves it. *)
Lemma stat_low : forall B (L : blk -> Prop) m m' o, obj_ok B L m o ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  forall l bs, o = OStat l bs -> forall a, u32 l + 4 <= a < u32 l + 12 + Z.of_nat (length bs) -> m' a = m a.
Proof.
  intros B L m m' o Hok Hlow l bs -> a Ha. cbn [obj_ok] in Hok. destruct Hok as (H100 & Hend & _).
  apply Hlow; lia.
Qed.

(* The word the list of the blocks past the thirteen classes starts at
   (address 12), after a step that writes no byte under the base but the
   heads. *)
Lemma low12 : forall B (m m' : Z -> Z), 100 <= B -> word m 12 = 0 ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) -> word m' 12 = 0.
Proof.
  intros B m m' HB H12 Hlow. rewrite (word_ext m' m 12); [exact H12 |].
  intros x Hx. apply Hlow; lia.
Qed.

(* A step that answers an object in place of those at pointer `q`. *)
Lemma world_step : forall B (L L' : blk -> Prop) F' m m' p' os q cq (onew : obj),
  (forall o, In o os -> obj_ok B L m o) -> word m 12 = 0 ->
  heap_inv B L' F' m' p' -> counted L' m' -> obj_ok B L' m' onew ->
  (forall x, L x -> x <> (u32 q, cq) -> L' x) ->
  (forall b a, L b -> b <> (u32 q, cq) -> fst b <= a < bend b -> m' a = m a) ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  world B L' F' m' p' (onew :: others q os).
Proof.
  intros B L L' F' m m' p' os q cq onew Hos H12 Inv' Hcn' Hnew Hstay Hkeep Hlow.
  split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact (low12 B m m' (proj1 Inv') H12 Hlow) |].
  intros o [<- | Ho]; [exact Hnew |].
  destruct (others_in q os o Ho) as [Hin Hne].
  apply (obj_ext B L L' m m' o (Hos o Hin)); [| exact (stat_low B L m m' o (Hos o Hin) Hlow)].
  intros c Hl.
  assert (Nb : (u32 (optr o), c) <> (u32 q, cq)) by (intros E; injection E as E1 _; contradiction).
  split; [exact (Hstay _ Hl Nb) |].
  intros a Ha. apply (Hkeep (u32 (optr o), c) a Hl Nb). unfold bend. cbn [fst snd]. lia.
Qed.

(* A step that answers an object and changes none. *)
Lemma world_add : forall B (L L' : blk -> Prop) F' m m' p' os (onew : obj),
  (forall o, In o os -> obj_ok B L m o) -> word m 12 = 0 ->
  heap_inv B L' F' m' p' -> counted L' m' -> obj_ok B L' m' onew ->
  (forall x, L x -> L' x) ->
  (forall b a, L b -> fst b <= a < bend b -> m' a = m a) ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  world B L' F' m' p' (onew :: os).
Proof.
  intros B L L' F' m m' p' os onew Hos H12 Inv' Hcn' Hnew Hsub Hkeep Hlow.
  split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact (low12 B m m' (proj1 Inv') H12 Hlow) |].
  intros o [<- | Ho]; [exact Hnew |].
  apply (obj_ext B L L' m m' o (Hos o Ho)); [| exact (stat_low B L m m' o (Hos o Ho) Hlow)].
  intros c Hl. split; [exact (Hsub _ Hl) |].
  intros a Ha. apply (Hkeep (u32 (optr o), c) a Hl). unfold bend. cbn [fst snd]. lia.
Qed.

(* A step that keeps every object: every live block stays live, and is as
   it was PAST ITS COUNT WORD (a table or bytes read no count word). *)
Lemma world_past : forall B (L L' : blk -> Prop) F' m m' p' os,
  (forall o, In o os -> obj_ok B L m o) -> word m 12 = 0 ->
  heap_inv B L' F' m' p' -> counted L' m' ->
  (forall x, L x -> L' x) ->
  (forall b a, L b -> fst b + 4 <= a < bend b -> m' a = m a) ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  world B L' F' m' p' os.
Proof.
  intros B L L' F' m m' p' os Hos H12 Inv' Hcn' Hsub Hpast Hlow.
  split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact (low12 B m m' (proj1 Inv') H12 Hlow) |].
  intros o Ho.
  apply (obj_ext B L L' m m' o (Hos o Ho)); [| exact (stat_low B L m m' o (Hos o Ho) Hlow)].
  intros c Hl. split; [exact (Hsub _ Hl) |].
  intros a Ha. apply (Hpast (u32 (optr o), c) a Hl). unfold bend. cbn [fst snd]. lia.
Qed.

(* The same, and an object answered besides. *)
Lemma world_add_past : forall B (L L' : blk -> Prop) F' m m' p' os (onew : obj),
  (forall o, In o os -> obj_ok B L m o) -> word m 12 = 0 ->
  heap_inv B L' F' m' p' -> counted L' m' -> obj_ok B L' m' onew ->
  (forall x, L x -> L' x) ->
  (forall b a, L b -> fst b + 4 <= a < bend b -> m' a = m a) ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  world B L' F' m' p' (onew :: os).
Proof.
  intros B L L' F' m m' p' os onew Hos H12 Inv' Hcn' Hnew Hsub Hpast Hlow.
  destruct (world_past B L L' F' m m' p' os Hos H12 Inv' Hcn' Hsub Hpast Hlow) as (I & C & Z0 & Os).
  split; [exact I |]. split; [exact C |]. split; [exact Z0 |].
  intros o [<- | Ho]; [exact Hnew | exact (Os o Ho)].
Qed.

(* A step that answers nothing and may take one block away: the objects at
   other pointers stay. *)
Lemma world_less : forall B (L L' : blk -> Prop) F' m m' p' os q cq,
  (forall o, In o os -> obj_ok B L m o) -> word m 12 = 0 ->
  heap_inv B L' F' m' p' -> counted L' m' ->
  (forall x, L x -> x <> (u32 q, cq) -> L' x) ->
  (forall b a, L b -> b <> (u32 q, cq) -> fst b <= a < bend b -> m' a = m a) ->
  (forall x, x < B -> ~ (48 <= x < 100) -> m' x = m x) ->
  world B L' F' m' p' (others q os).
Proof.
  intros B L L' F' m m' p' os q cq Hos H12 Inv' Hcn' Hstay Hkeep Hlow.
  split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact (low12 B m m' (proj1 Inv') H12 Hlow) |].
  intros o Ho.
  destruct (others_in q os o Ho) as [Hin Hne].
  apply (obj_ext B L L' m m' o (Hos o Hin)); [| exact (stat_low B L m m' o (Hos o Hin) Hlow)].
  intros c Hl.
  assert (Nb : (u32 (optr o), c) <> (u32 q, cq)) by (intros E; injection E as E1 _; contradiction).
  split; [exact (Hstay _ Hl Nb) |].
  intros a Ha. apply (Hkeep (u32 (optr o), c) a Hl Nb). unfold bend. cbn [fst snd]. lia.
Qed.

(* A list or a string of the list is one the join may be given. *)
Lemma obytes_readable : forall B (L : blk -> Prop) m o l bs,
  obj_ok B L m o -> obytes o = Some (l, bs) ->
  readable B L m l /\ word m (u32 l + 4) = Z.of_nat (length bs)
  /\ (forall i, (i < length bs)%nat -> mbyte m (u32 l + 12 + Z.of_nat i) = nth i bs 0).
Proof.
  intros B L m [t c | l0 bs0 | l0 bs0 | q] l bs Hok E; cbn [obj_ok obytes] in *; [discriminate E | | | discriminate E];
    injection E as -> ->.
  - destruct Hok as (cl & Hl & Hlen & Hfit & Hbs).
    split; [left; exists cl; split; [exact Hl | rewrite Hlen; exact Hfit] |]. split; [exact Hlen | exact Hbs].
  - destruct Hok as (H100 & Hend & Hlen & Hbs).
    split; [right; split; [exact H100 | rewrite Hlen; exact Hend] |]. split; [exact Hlen | exact Hbs].
Qed.

(* ── code that is none of the routines ── *)

Lemma obj_blk : forall B (L : blk -> Prop) m o, obj_ok B L m o -> olive o = true -> exists c, L (u32 (optr o), c).
Proof.
  intros B L m [t c | l bs | l bs | q] H Hv; cbn [obj_ok optr olive] in *; [| | discriminate Hv |].
  - destruct H as (ct & Hl & _). exists ct. exact Hl.
  - destruct H as (cl & Hl & _). exists cl. exact Hl.
  - exact H.
Qed.

(* A memory that differs only under the heap's base -- the heads, the word
   at address 12 and the static strings of the list apart: the same world. *)
Lemma world_off : forall B L F m m' p os,
  world B L F m p os ->
  (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x -> m' x = m x) ->
  (forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x) ->
  world B L F m' p os.
Proof.
  intros B L F m m' p os (Inv & Hcn & H12 & Hos) Hout Hst.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  split.
  { apply (heap_frame B L F m m' p Inv).
    - intros c Hc. apply word_ext. intros x Hx. unfold hslot in Hx. apply Hout. lia.
    - intros b Hf. apply word_ext. intros x Hx. destruct (Hin b (or_intror Hf)) as (_ & Bb & _). apply Hout. lia.
    - intros b Hl. apply word_ext. intros x Hx. destruct (Hin b (or_introl Hl)) as (_ & Bb & _). apply Hout. lia. }
  split.
  { intros b Hb. destruct (Hin b (or_introl Hb)) as (_ & Bb & _).
    rewrite (word_ext m' m (fst b)); [exact (Hcn b Hb) |]. intros x Hx. apply Hout. lia. }
  split; [rewrite (word_ext m' m 12); [exact H12 | intros x Hx; apply Hout; lia] |].
  intros o Ho. apply (obj_ext B L L m m' o (Hos o Ho)); [| intros l bs -> a Ha; exact (Hst l bs a Ho Ha)].
  intros c Hl. split; [exact Hl |]. intros a Ha. destruct (Hin _ (or_introl Hl)) as (_ & Bb & _). cbn [fst] in Bb.
  apply Hout. lia.
Qed.

(* The frontier further on: every block ends at or under the frontier it had. *)
Lemma world_raise : forall B L F m p p' os,
  world B L F m p os -> p <= p' < M32 -> world B L F m p' os.
Proof.
  intros B L F m p p' os ((HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) & Hcn & H12 & Hos) Hp.
  split; [| split; [exact Hcn | split; [exact H12 | exact Hos]]].
  split; [exact HB |]. split; [lia |]. split; [lia |].
  split; [intros b Hb; destruct (Hin b Hb) as (Hc & Bb & Eb); split; [exact Hc | split; [exact Bb | lia]] |].
  split; [exact Hoff |]. split; [exact Hlf |]. split; [exact Hch | exact Hcap].
Qed.

(* The free lists forgotten (GuardPartHeapFree.v's `heap_forget`): the same
   objects, in a world of no free block. *)
Lemma world_forget : forall B L F m m' p os,
  world B L F m p os ->
  (forall c, 0 <= c < 13 -> word m' (hslot c) = 0) ->
  (forall x, 12 <= x < 16 \/ B <= x < p -> m' x = m x) ->
  (forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x) ->
  world B L (fun _ => []) m' p os.
Proof.
  intros B L F m m' p os (Inv & Hcn & H12 & Hos) Hz Hout Hst.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  assert (Hblk : forall b, L b -> forall x, fst b <= x < fst b + 16 -> m' x = m x).
  { intros b Ho x Hx. destruct (Hin b (or_introl Ho)) as (Hc & Bb & Eb). pose proof (bsz_range _ Hc) as Bc.
    unfold bend in Eb. apply Hout. lia. }
  split; [apply (heap_forget B L F m m' p Inv Hz); intros x Hx; apply Hout; lia |].
  split.
  { intros b Hb. rewrite (word_ext m' m (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. apply (Hblk b Hb). lia. }
  split; [rewrite (word_ext m' m 12); [exact H12 | intros x Hx; apply Hout; lia] |].
  intros o Ho. apply (obj_ext B L L m m' o (Hos o Ho)); [| intros l bs -> a Ha; exact (Hst l bs a Ho Ha)].
  intros c Hl. split; [exact Hl |]. intros a Ha. destruct (Hin _ (or_introl Hl)) as (_ & Bb & Eb).
  unfold bend in Eb. cbn [fst snd] in Bb, Eb. apply Hout. lia.
Qed.

(* The same when the memory differs AT OR ABOVE THE FRONTIER too: a world
   reads its blocks, and every block ends at or under the frontier. *)
Lemma world_under : forall B L F m m' p os,
  world B L F m p os ->
  (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < p -> m' x = m x) ->
  (forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x) ->
  world B L F m' p os.
Proof.
  intros B L F m m' p os (Inv & Hcn & H12 & Hos) Hout Hst.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  assert (Hblk : forall b, occ L F b -> forall x, fst b <= x < fst b + 16 -> m' x = m x).
  { intros b Ho x Hx. destruct (Hin b Ho) as (Hc & Bb & Eb). pose proof (bsz_range _ Hc) as Bc.
    unfold bend in Eb. apply Hout. lia. }
  split.
  { apply (heap_frame B L F m m' p Inv).
    - intros c Hc. apply word_ext. intros x Hx. unfold hslot in Hx. apply Hout. lia.
    - intros b Hf. apply word_ext. intros x Hx. apply (Hblk b (or_intror Hf)). lia.
    - intros b Hl. apply word_ext. intros x Hx. apply (Hblk b (or_introl Hl)). lia. }
  split.
  { intros b Hb. rewrite (word_ext m' m (fst b)); [exact (Hcn b Hb) |].
    intros x Hx. apply (Hblk b (or_introl Hb)). lia. }
  split; [rewrite (word_ext m' m 12); [exact H12 | intros x Hx; apply Hout; lia] |].
  intros o Ho. apply (obj_ext B L L m m' o (Hos o Ho)); [| intros l bs -> a Ha; exact (Hst l bs a Ho Ha)].
  intros c Hl. split; [exact Hl |]. intros a Ha. destruct (Hin _ (or_introl Hl)) as (_ & Bb & Eb).
  unfold bend in Eb. cbn [fst snd] in Bb, Eb. apply Hout. lia.
Qed.

(* A memory that differs, at the heads and from the base up, only inside one
   live block -- its length word and its bytes up to its capacity word: the
   heap in the invariant, the counts as they were, and every object at
   another pointer what it was. *)
Lemma world_code : forall B L F m m' p os q cq,
  world B L F m p os -> L (u32 q, cq) ->
  (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < p -> ~ (u32 q + 4 <= x < u32 q + 8) ->
             ~ (u32 q + 12 <= x < u32 q + 12 + word m (u32 q + 8)) -> m' x = m x) ->
  (forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x) ->
  heap_inv B L F m' p /\ counted L m' /\ word m' 12 = 0 /\ (forall o, In o (others q os) -> obj_ok B L m' o)
  /\ word m (u32 q + 8) = bsz cq - 12.
Proof.
  intros B L F m m' p os q cq (Inv & Hcn & H12 & Hos) Hl0 Hout Hst.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  destruct (Hin (u32 q, cq) (or_introl Hl0)) as (C0 & B0 & E0). unfold bend in E0. cbn [fst snd] in C0, B0, E0.
  pose proof (bsz_range cq C0) as S0.
  pose proof (Hcap (u32 q, cq) Hl0) as Ecap. cbn [fst snd] in Ecap.
  rewrite Ecap in Hout.
  assert (Far : forall b x, occ L F b -> b <> (u32 q, cq) -> fst b <= x < bend b -> m' x = m x).
  { intros b x Hb Nb Hx. destruct (Hin b Hb) as (Cb & Bb & Eb). unfold bend in Eb.
    destruct (Hoff b (u32 q, cq) Hb (or_introl Hl0)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. unfold bend in Hx. apply Hout; lia. }
  split.
  { apply (heap_frame B L F m m' p Inv).
    - intros c Hc. apply word_ext. intros x Hx. unfold hslot in Hx. apply Hout; lia.
    - intros b Hf. apply word_ext. intros x Hx.
      destruct (Hin b (or_intror Hf)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
      apply (Far b x (or_intror Hf)); [intros E; apply (Hlf _ Hl0); rewrite <- E; exact Hf | unfold bend; lia].
    - intros b Hl. apply word_ext. intros x Hx.
      destruct (Hin b (or_introl Hl)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
      unfold bend in Eb.
      destruct (Hoff b (u32 q, cq) (or_introl Hl) (or_introl Hl0)) as [E | O].
      + subst b. cbn [fst] in Hx. apply Hout; lia.
      + unfold off, bend in O. cbn [fst snd] in O. apply Hout; lia. }
  split.
  { intros b Hb. destruct (Hin b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
    unfold bend in Eb.
    rewrite (word_ext m' m (fst b)); [exact (Hcn b Hb) |]. intros x Hx.
    destruct (Hoff b (u32 q, cq) (or_introl Hb) (or_introl Hl0)) as [E | O].
    + subst b. cbn [fst] in Hx. apply Hout; lia.
    + unfold off, bend in O. cbn [fst snd] in O. apply Hout; lia. }
  split; [rewrite (word_ext m' m 12); [exact H12 | intros x Hx; apply Hout; lia] |].
  split; [| exact Ecap].
  intros o Ho. destruct (others_in q os o Ho) as [Hino Hne].
  apply (obj_ext B L L m m' o (Hos o Hino)); [| intros l bs -> a Ha; exact (Hst l bs a Hino Ha)].
  intros c Hl. split; [exact Hl |]. intros a Ha.
  apply (Far (u32 (optr o), c) a (or_introl Hl));
    [intros E; injection E as E1 _; contradiction | unfold bend; cbn [fst snd]; lia].
Qed.

(* A memory that differs, at the heads and from the base up, only in the
   COUNT word of one live block, left at least one: the same world, every
   object of the list still what it was -- the invariant reads no count
   word, and neither does a table or bytes in a block. *)
Lemma world_count : forall B L F m m' p os q cq,
  world B L F m p os -> L (u32 q, cq) ->
  (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < p -> ~ (u32 q <= x < u32 q + 4) -> m' x = m x) ->
  (forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x) ->
  1 <= word m' (u32 q) ->
  world B L F m' p os.
Proof.
  intros B L F m m' p os q cq (Inv & Hcn & H12 & Hos) Hl0 Hout Hst Hone.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  destruct (Hin (u32 q, cq) (or_introl Hl0)) as (C0 & B0 & E0). unfold bend in E0. cbn [fst snd] in C0, B0, E0.
  pose proof (bsz_range cq C0) as S0.
  assert (Far : forall b x, occ L F b -> b <> (u32 q, cq) -> fst b <= x < bend b -> m' x = m x).
  { intros b x Hb Nb Hx. destruct (Hin b Hb) as (Cb & Bb & Eb). unfold bend in Eb.
    destruct (Hoff b (u32 q, cq) Hb (or_introl Hl0)) as [E | O]; [contradiction |].
    unfold off, bend in O. cbn [fst snd] in O. unfold bend in Hx. apply Hout; lia. }
  assert (Own : forall b x, L b -> fst b + 4 <= x < bend b -> m' x = m x).
  { intros b x Hb Hx. destruct (Hin b (or_introl Hb)) as (Cb & Bb & Eb). unfold bend in Eb.
    destruct (Hoff b (u32 q, cq) (or_introl Hb) (or_introl Hl0)) as [E | O].
    - subst b. unfold bend in Hx. cbn [fst snd] in Hx. apply Hout; lia.
    - unfold off, bend in O. cbn [fst snd] in O. unfold bend in Hx. apply Hout; lia. }
  split.
  { apply (heap_frame B L F m m' p Inv).
    - intros c Hc. apply word_ext. intros x Hx. unfold hslot in Hx. apply Hout; lia.
    - intros b Hf. apply word_ext. intros x Hx.
      destruct (Hin b (or_intror Hf)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
      apply (Far b x (or_intror Hf)); [intros E; apply (Hlf _ Hl0); rewrite <- E; exact Hf | unfold bend; lia].
    - intros b Hl. apply word_ext. intros x Hx.
      destruct (Hin b (or_introl Hl)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
      apply (Own b x Hl). unfold bend. lia. }
  split.
  { intros b Hb. destruct (Hin b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
    unfold bend in Eb.
    destruct (Hoff b (u32 q, cq) (or_introl Hb) (or_introl Hl0)) as [E | O].
    - subst b. cbn [fst]. exact Hone.
    - rewrite (word_ext m' m (fst b)); [exact (Hcn b Hb) |]. intros x Hx.
      apply (Far b x (or_introl Hb)); [intros E; subst b; unfold off, bend in O; cbn [fst snd] in O; lia |
                                       unfold bend; lia]. }
  split; [rewrite (word_ext m' m 12); [exact H12 | intros x Hx; apply Hout; lia] |].
  intros o Ho. apply (obj_ext B L L m m' o (Hos o Ho)); [| intros l bs -> a Ha; exact (Hst l bs a Ho Ha)].
  intros c Hl. split; [exact Hl |]. intros a Ha. apply (Own (u32 (optr o), c) a Hl). unfold bend. cbn [fst snd]. lia.
Qed.

(* ── the bytes of two strings joined ── *)

Lemma len_cat : forall (xs ys : list Z), length (xs ++ ys) = (length xs + length ys)%nat.
Proof. intros xs ys. induction xs as [|x xs IH]; [reflexivity |]. cbn [app length]. rewrite IH. reflexivity. Qed.

Lemma holds_cat : forall (M' mem : Z -> Z) r a b (xs ys : list Z),
  (forall i, 0 <= i < Z.of_nat (length xs) -> mbyte M' (r + 12 + i) = mbyte mem (a + 12 + i)) ->
  (forall i, 0 <= i < Z.of_nat (length ys) ->
     mbyte M' (r + 12 + Z.of_nat (length xs) + i) = mbyte mem (b + 12 + i)) ->
  (forall i, (i < length xs)%nat -> mbyte mem (a + 12 + Z.of_nat i) = nth i xs 0) ->
  (forall i, (i < length ys)%nat -> mbyte mem (b + 12 + Z.of_nat i) = nth i ys 0) ->
  forall i, (i < length (xs ++ ys))%nat -> mbyte M' (r + 12 + Z.of_nat i) = nth i (xs ++ ys) 0.
Proof.
  intros M' mem r a b xs ys Ha Hb Hxs Hys i Hi. rewrite len_cat in Hi.
  destruct (Nat.lt_ge_cases i (length xs)) as [Hlt | Hge].
  - rewrite app_nth1 by exact Hlt. rewrite Ha by lia. apply Hxs. exact Hlt.
  - rewrite app_nth2 by exact Hge.
    replace (r + 12 + Z.of_nat i) with (r + 12 + Z.of_nat (length xs) + Z.of_nat (i - length xs)) by lia.
    rewrite Hb by lia. apply Hys. lia.
Qed.

(* ── the bytes a block of the allocator's holds ── *)

Definition bytes_at (m : Z -> Z) (r : Z) (n : nat) : list Z :=
  map (fun i => mbyte m (u32 r + 12 + Z.of_nat i)) (seq 0 n).

Lemma len_map_seq : forall (g : nat -> Z) k a, length (map g (seq a k)) = k.
Proof.
  intros g k. induction k as [|k IH]; intros a; [reflexivity |]. cbn [seq map length]. rewrite IH. reflexivity.
Qed.

Lemma nth_map_seq : forall (g : nat -> Z) k a i, (i < k)%nat -> nth i (map g (seq a k)) 0 = g (a + i)%nat.
Proof.
  intros g k. induction k as [|k IH]; intros a i Hi; [lia |].
  cbn [seq map]. destruct i as [|i]; cbn [nth]; [f_equal; lia |].
  rewrite IH by lia. f_equal. lia.
Qed.

Lemma outst_end : forall o s, outst o s -> end_state o = Some s.
Proof. intros o s H. destruct o; cbn [outst] in H; try contradiction; subst; reflexivity. Qed.

(* ══ THE CALLS ═════════════════════════════════════════════════════════ *)

Section Calls.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable wasm : list Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Variable al gl : Z.
Variable B : Z.

(* An answer of the module's own execution of function `f`, at whatever fuel
   and depth, that is a state. *)
Definition ends (f : Z) (loc mem glo : Z -> Z) (s' : cst) (path : list nat) (ev : nat) : Prop :=
  exists d fuel tr o,
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev) = Some (tr, o)
    /\ end_state o = Some s'.

(* The allocator's premises for a block of `n` bytes. *)
Definition al_ok (path : list nat) (ev : nat) (mem glo : Z -> Z) (n : Z) : Prop :=
  al_over n = false /\ al_classed uo (al_sz n) = true
  /\ (al_head uo mem (al_sz n) = 0 ->
        al_wrap uo (glo gl) (al_sz n) = false /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz n)).

(* The bytes of every static string of a list, as they were. *)
Definition stats_kept (os : list obj) (m m' : Z -> Z) : Prop :=
  forall l bs x, In (OStat l bs) os -> u32 l + 4 <= x < u32 l + 12 + Z.of_nat (length bs) -> m' x = m x.

Inductive calls_from (mem glo : Z -> Z) (os : list obj) : (Z -> Z) -> (Z -> Z) -> list obj -> Prop :=
  | CF0 : calls_from mem glo os mem glo os
  | CFNew : forall mem1 glo1 os1 cs f path loc ev s' r rest,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al), true) (mnews_heap wasm cs) ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
      al_ok path ev mem1 glo1 (mn_size (loc 0)) ->
      calls_from mem glo os (cmem s') (cglo s') (OTab r 0 :: os1)
  | CFPut : forall mem1 glo1 os1 cs fs f dc ins cmp bal ra rb path loc ev s' r rest c,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
      In (OTab (loc 0) c) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      (ms_room mem1 (loc 0) = false -> al_ok path ev mem1 glo1 (ms_size mem1 (loc 0))) ->
      calls_from mem glo os (cmem s') (cglo s') (OTab r (c + 1) :: others (loc 0) os1)
  | CFPush : forall mem1 glo1 os1 cs f cp dc path loc ev s' r rest bs,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
      In (OBytes (loc 0) bs) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      (p8_full mem1 (loc 0) = true -> al_ok path ev mem1 glo1 (p8_newcap mem1 (loc 0))) ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r (bs ++ le8 (loc 1)) :: others (loc 0) os1)
  | CFResv : forall mem1 glo1 os1 cs f cp ex dc g path loc ev s' r rest bs,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
      In (OBytes (loc 0) bs) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      (rv_short mem1 (loc 0) (loc 1) = true ->
         rv_shared mem1 (loc 0) = false /\ al_ok path ev mem1 glo1 (rv_newcap mem1 (loc 0) (loc 1))) ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r bs :: others (loc 0) os1)
  (* the push and the routine that keeps room GIVEN A STATIC LIST: a list of
     the module's data (full; short of the room asked for), four bytes past
     its header under the heap's base, its length not more than its capacity
     word and that word not more than 65,524, under the floor the releasing
     routine tests (`gd`: the first global that routine's tree reads) as the
     step finds the globals -- and, for the routine that keeps room, under
     its own floor too. The answer is bytes in a block; the static list
     stays an object. *)
  | CFPushS : forall mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, cp, dc), true) (push8s_heap wasm cs) -> floor_of wasm dc gd ->
      In (OStat (loc 0) bs) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      u32 (loc 0) + 16 <= B -> rv_below glo1 gd (loc 0) = true ->
      p8_full mem1 (loc 0) = true ->
      Z.of_nat (length bs) <= p8_cap mem1 (loc 0) -> p8_cap mem1 (loc 0) <= 65524 ->
      al_ok path ev mem1 glo1 (p8_newcap mem1 (loc 0)) ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r (bs ++ le8 (loc 1)) :: os1)
  | CFResvS : forall mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest bs,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) -> floor_of wasm dc gd ->
      In (OStat (loc 0) bs) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      u32 (loc 0) + 16 <= B -> rv_below glo1 g (loc 0) = true -> rv_below glo1 gd (loc 0) = true ->
      rv_short mem1 (loc 0) (loc 1) = true ->
      Z.of_nat (length bs) <= rv_cap mem1 (loc 0) -> rv_cap mem1 (loc 0) <= 65524 ->
      al_ok path ev mem1 glo1 (rv_newcap mem1 (loc 0) (loc 1)) ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r bs :: os1)
  (* the join: each string an object of the list that is bytes -- in a live
     block or static *)
  | CFCat : forall mem1 glo1 os1 fs f path loc ev s' r rest oa ob xs ys,
      calls_from mem glo os mem1 glo1 os1 ->
      In (f, al, true) (concats_heap wasm fs) ->
      In oa os1 -> obytes oa = Some (loc 0, xs) -> In ob os1 -> obytes ob = Some (loc 1, ys) ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      al_ok path ev mem1 glo1 (asked loc mem1) ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r (xs ++ ys) :: os1)
  (* a call of the allocator itself, entered with one operand: the block it
     answers, holding whatever bytes are there *)
  | CFAlloc : forall mem1 glo1 os1 path e n s' r rest,
      calls_from mem glo os mem1 glo1 os1 ->
      alloc_shape (module_trees wasm) al = true ->
      ends al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat -> cstk s' = r :: rest ->
      al_ok path e mem1 glo1 n ->
      calls_from mem glo os (cmem s') (cglo s')
                 (OBytes r (bytes_at (cmem s') r (Z.to_nat (u32 n))) :: os1)
  (* a static string is taken into the list: nothing is run *)
  | CFStat : forall mem1 glo1 os1 l bs,
      calls_from mem glo os mem1 glo1 os1 ->
      100 <= u32 l -> u32 l + 12 + Z.of_nat (length bs) <= B ->
      word mem1 (u32 l + 4) = Z.of_nat (length bs) ->
      (forall i, (i < length bs)%nat -> mbyte mem1 (u32 l + 12 + Z.of_nat i) = nth i bs 0) ->
      calls_from mem glo os mem1 glo1 (OStat l bs :: os1)
  (* code that is none of the routines and keeps off the heap: the frontier
     global as it was, and every global NO BODY OF THE MODULE SETS (any other
     global whatever), and the heads, the word at address 12, every byte from
     the base up TO THE FRONTIER and the static strings of the list as they
     were. A byte at or above the frontier may be anything: code that used
     the memory there and left the frontier, the heads and everything under
     the frontier as they were is such a step. *)
  | CFOff : forall mem1 glo1 os1 (m' g' : Z -> Z),
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = glo1 gl -> (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (glo1 gl) -> m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      calls_from mem glo os m' g' os1
  (* code that also writes inside ONE object's block -- its length word and
     its bytes up to its capacity word: that object is after A LIVE BLOCK OF
     WHICH NOTHING IS SAID BUT THAT (`OBlk`: it can still be written in,
     counted, and given up) *)
  | CFIn : forall mem1 glo1 os1 (m' g' : Z -> Z) o,
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = glo1 gl -> (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      In o os1 -> olive o = true ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (glo1 gl) ->
                 ~ (u32 (optr o) + 4 <= x < u32 (optr o) + 8) ->
                 ~ (u32 (optr o) + 12 <= x < u32 (optr o) + 12 + word mem1 (u32 (optr o) + 8)) ->
                 m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      calls_from mem glo os m' g' (OBlk (optr o) :: others (optr o) os1)
  (* the same of ANY live object (bytes, a table, a block of which nothing
     was said), and the bytes it holds after: a length within the capacity
     word, and the bytes read from the memory left *)
  | CFSet : forall mem1 glo1 os1 (m' g' : Z -> Z) o bs',
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = glo1 gl -> (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      In o os1 -> olive o = true ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (glo1 gl) ->
                 ~ (u32 (optr o) + 4 <= x < u32 (optr o) + 8) ->
                 ~ (u32 (optr o) + 12 <= x < u32 (optr o) + 12 + word mem1 (u32 (optr o) + 8)) -> m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      word m' (u32 (optr o) + 4) = Z.of_nat (length bs') ->
      Z.of_nat (length bs') <= word mem1 (u32 (optr o) + 8) ->
      (forall i, (i < length bs')%nat -> mbyte m' (u32 (optr o) + 12 + Z.of_nat i) = nth i bs' 0) ->
      calls_from mem glo os m' g' (OBytes (optr o) bs' :: others (optr o) os1)
  (* code that changes the COUNT word of one object's block -- a reference
     taken or given back -- and leaves it at least one: every object stays *)
  | CFCount : forall mem1 glo1 os1 (m' g' : Z -> Z) o,
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = glo1 gl -> (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      In o os1 -> olive o = true ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (glo1 gl) -> ~ (u32 (optr o) <= x < u32 (optr o) + 4) ->
                 m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      1 <= word m' (u32 (optr o)) ->
      calls_from mem glo os m' g' os1
  (* the routine that GIVES A BLOCK UP, called on an object of the list (a
     reference given back): the object is no object after. Its block is
     free when it lay at or above the floor and its count was one, and else
     stays live with its count one less (GuardPartHeapDrop.v) *)
  | CFDrop : forall mem1 glo1 os1 dc path loc ev s' o,
      calls_from mem glo os mem1 glo1 os1 ->
      dec_shape (module_trees wasm) dc = true ->
      In o os1 -> olive o = true -> loc 0 = optr o ->
      ends dc loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') (others (optr o) os1)
  (* the routine that TAKES A REFERENCE, called on a live object of the
     list: the count of its block one more (GuardPartInc.v); every object
     stays *)
  | CFInc : forall mem1 glo1 os1 ic path loc ev s' o,
      calls_from mem glo os mem1 glo1 os1 ->
      inc_shape (module_trees wasm) ic = true ->
      In o os1 -> olive o = true -> loc 0 = optr o ->
      word mem1 (u32 (optr o)) < 4294967295 ->
      ends ic loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') os1
  (* the same routine called on a pointer under the floor it tests (static
     data): nothing is written *)
  | CFIncS : forall mem1 glo1 os1 ic gi path loc ev s',
      calls_from mem glo os mem1 glo1 os1 ->
      inc_shape (module_trees wasm) ic = true -> floor_of wasm ic gi ->
      rv_below glo1 gi (loc 0) = true ->
      ends ic loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') os1
  (* THE OLD OBJECT KEPT. The push of a FULL list the routine does not give
     up -- under the floor the releasing routine tests, or its count word not
     one (a second owner holds it): the old list stays an object of the list
     beside the list answered (GuardPartHeapList.v's `module_push8_kept`) *)
  | CFPushKept : forall mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs,
      calls_from mem glo os mem1 glo1 os1 ->
      In ((f, al, cp, dc), true) (push8s_heap wasm cs) -> floor_of wasm dc gd ->
      In (OBytes (loc 0) bs) os1 ->
      ends f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
      p8_full mem1 (loc 0) = true -> al_ok path ev mem1 glo1 (p8_newcap mem1 (loc 0)) ->
      list_gone (cglo s') gd mem1 (loc 0) = false ->
      calls_from mem glo os (cmem s') (cglo s') (OBytes r (bs ++ le8 (loc 1)) :: os1)
  (* and the routine that gives a block up called on an object it does not
     free -- under its floor, or its count word not one: the object STAYS an
     object, its count one less or as it was *)
  | CFDropKept : forall mem1 glo1 os1 dc gd path loc ev s' o,
      calls_from mem glo os mem1 glo1 os1 ->
      dec_shape (module_trees wasm) dc = true -> floor_of wasm dc gd ->
      In o os1 -> olive o = true -> loc 0 = optr o ->
      list_gone glo1 gd mem1 (loc 0) = false ->
      ends dc loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') os1
  (* the same routine called on an address under its floor -- static data,
     whether an object of the list or not: nothing is written *)
  | CFDropS : forall mem1 glo1 os1 dc gd path loc ev s',
      calls_from mem glo os mem1 glo1 os1 ->
      dec_shape (module_trees wasm) dc = true -> floor_of wasm dc gd ->
      rv_below glo1 gd (loc 0) = true ->
      ends dc loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') os1
  (* A BLOCK TAKEN AT THE FRONTIER by code that is not the allocator -- what
     the compiler's allocation written into its caller leaves (GuardPartHeap
     .v's `bump_mem`: the three words of a block's header at the frontier,
     count one, a length, the capacity of class `c`) with the frontier past
     the block. The block is a live block of which nothing more is said.
     NOTHING HERE ASKS THE BLOCK TO LIE INSIDE THE MEMORY: the reference run's
     memory is every address (the allocator's own step asks room, or the
     environment's answer to `memory.grow`: `al_ok`). *)
  | CFBump : forall mem1 glo1 os1 (g' : Z -> Z) n c,
      calls_from mem glo os mem1 glo1 os1 ->
      0 <= c < 13 -> u32 (glo1 gl) + bsz c < M32 ->
      g' gl = u32 (glo1 gl) + bsz c ->
      (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      calls_from mem glo os (bump_mem mem1 (u32 (glo1 gl)) n c) g' (OBlk (u32 (glo1 gl)) :: os1)
  (* THE FREE ROUTINE CALLED BY ITSELF on a live object of the list
     (GuardPartHeapFree.v): no count is read. The block is free, first on its
     class's list, and the object is no object after. What a window of the
     compiler's regions does, when it closes, with the block it kept its
     state in. *)
  | CFFree : forall mem1 glo1 os1 fr path loc ev s' o,
      calls_from mem glo os mem1 glo1 os1 ->
      free_shape (module_trees wasm) fr = true ->
      In o os1 -> olive o = true -> loc 0 = optr o ->
      ends fr loc mem1 glo1 s' path ev ->
      calls_from mem glo os (cmem s') (cglo s') (others (optr o) os1)
  (* THE FREE LISTS FORGOTTEN: code that sets the thirteen heads to zero and
     leaves the frontier global, every global no body sets, the word at
     address 12, every byte from the base up to the frontier and the static
     strings as they were. Every object stays; no block is free after (the
     blocks that were are handed out no more). What a window of the
     compiler's regions does when it opens. *)
  | CFForget : forall mem1 glo1 os1 (m' g' : Z -> Z),
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = glo1 gl -> (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      (forall c, 0 <= c < 13 -> word m' (hslot c) = 0) ->
      (forall x, 12 <= x < 16 \/ B <= x < u32 (glo1 gl) -> m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      calls_from mem glo os m' g' os1
  (* THE FRONTIER MOVED ON, NO BLOCK MADE: code that sets the frontier global
     to a number at or above what it was (under 2^32) and leaves every global
     no body sets, the heads, the word at address 12, every byte from the
     base up to the OLD frontier and the static strings as they were. What
     lies between the two frontiers is no block: the allocator hands none of
     it out, and what the code keeps there is no object of the list. *)
  | CFRaise : forall mem1 glo1 os1 (m' g' : Z -> Z),
      calls_from mem glo os mem1 glo1 os1 ->
      u32 (glo1 gl) <= g' gl < M32 ->
      (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (glo1 gl) -> m' x = mem1 x) ->
      stats_kept os1 mem1 m' ->
      calls_from mem glo os m' g' os1
  (* BACK TO A STATE A CHAIN COMES TO: code that leaves the frontier's
     global what it is at A STATE A CHAIN FROM THE SAME START COMES TO (`m0`,
     `g0`, `os0`: any such state -- nothing asks that the chain to the state
     the code started from, `mem1`, went through it), and the heads, the word
     at address 12, every byte from the base up to THAT frontier and that
     state's static strings as they are THERE; every global no body sets as
     the state the code started from has it. The objects are that state's:
     what was taken at or above that frontier since is no block any more.
     What the closing of a window of
     the compiler's regions leaves -- the heads, the word at 12 and the
     frontier put back from the block they were kept in -- when no byte
     under that frontier is other than it was at the opening. THAT is asked
     here, as bytes, and read of no tree. *)
  | CFBack : forall m0 g0 os0 mem1 glo1 os1 (m' g' : Z -> Z),
      calls_from mem glo os m0 g0 os0 ->
      calls_from mem glo os mem1 glo1 os1 ->
      g' gl = g0 gl ->
      (forall g, never_sets (module_trees wasm) g = true -> g' g = glo1 g) ->
      (forall x, 12 <= x < 16 \/ 48 <= x < 100 \/ B <= x < u32 (g0 gl) -> m' x = m0 x) ->
      stats_kept os0 m0 m' ->
      calls_from mem glo os m' g' os0.

End Calls.

(* CHAINS COMPOSE: a chain from where a chain ends is a chain from where that
   one began. That is all this says. That a FUNCTION's execution is made of
   what its own writing instructions and its calls do is another statement
   (GuardPartLeaves.v's `mfun_leaves`), and that a writing instruction is a
   step of the chain is its premise. *)
Theorem calls_trans : forall uo bo wasm tbl Env Tgt al gl B mem glo os m1 g1 o1 m2 g2 o2,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os m1 g1 o1 ->
  calls_from uo bo wasm tbl Env Tgt al gl B m1 g1 o1 m2 g2 o2 ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os m2 g2 o2.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B mem glo os m1 g1 o1 m2 g2 o2 H1 H2.
  induction H2 as
    [ | mem1 glo1 os1 cs f path loc ev s' r rest Hc IH Hm He Est Hcap Hsz Hal
      | mem1 glo1 os1 cs fs f dc ins cmp bal ra rb path loc ev s' r rest c Hc IH Hm Hcm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp ex dc g path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hfull Hlc Hcap65 Hal
      | mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hbelowd Hshort
          Hlc Hcap65 Hal
      | mem1 glo1 os1 fs f path loc ev s' r rest oa ob xs ys Hc IH Hm Hina Ea Hinb Eb He Est Hal
      | mem1 glo1 os1 path e n s' r rest Hc IH Hsh He Est Hal
      | mem1 glo1 os1 l bs Hc IH H100 Hend Hlen Hbs
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hout Hst
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst
      | mem1 glo1 os1 m' g' o bs' Hc IH Eg Ek Hin Hv Hout Hst Hlen' Hfit' Hbs'
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst Hone
      | mem1 glo1 os1 dc path loc ev s' o Hc IH Hd Hin Hv El He
      | mem1 glo1 os1 ic path loc ev s' o Hc IH Hi Hin Hv El Hmax He
      | mem1 glo1 os1 ic gi path loc ev s' Hc IH Hi Hfl Hbel He
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hfull Hal Hkept
      | mem1 glo1 os1 dc gd path loc ev s' o Hc IH Hd Hfl Hin Hv El Hkept He
      | mem1 glo1 os1 dc gd path loc ev s' Hc IH Hd Hfl Hbel He
      | mem1 glo1 os1 g' n c Hc IH Hcls Hfit Eg' Ek
      | mem1 glo1 os1 fr path loc ev s' o Hc IH Hfr Hin Hv El He
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hz Hout Hst
      | mem1 glo1 os1 m' g' Hc IH Hup Ek Hout Hst
      | m0 g0 os0 mem1 glo1 os1 m' g' Hc0 IH0 Hc IH Eg Ek Hout Hst ].
  - exact H1.
  - eapply CFNew; eauto.
  - eapply CFPut with (c := c); eauto.
  - eapply CFPush; eauto.
  - eapply CFResv; eauto.
  - eapply CFPushS; eauto.
  - eapply CFResvS; eauto.
  - eapply CFCat with (oa := oa) (ob := ob); eauto.
  - eapply CFAlloc; eauto.
  - eapply CFStat; eauto.
  - eapply CFOff; eauto.
  - eapply CFIn; eauto.
  - eapply CFSet; eauto.
  - eapply CFCount with (o := o); eauto.
  - eapply CFDrop; eauto.
  - eapply CFInc with (o := o); eauto.
  - eapply CFIncS with (gi := gi); eauto.
  - eapply CFPushKept; eauto.
  - eapply CFDropKept with (gd := gd); eauto.
  - eapply CFDropS with (gd := gd); eauto.
  - eapply CFBump; eauto.
  - eapply CFFree; eauto.
  - eapply CFForget; eauto.
  - eapply CFRaise; eauto.
  - eapply CFBack; [exact IH0 | exact IH | exact Eg | exact Ek | exact Hout | exact Hst].
Qed.

(* An answer that is a state is the answer a theorem of the form "with fuel
   enough, `mfun` ends in ..." names (GuardPartModMono.v). *)
Lemma ends_same : forall uo bo wasm tbl Env Tgt f loc mem glo s' path ev d' Fu tr' o' s2,
  ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev ->
  (forall fuel, (Fu <= fuel)%nat ->
     mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d' fuel path f (mkC loc [] mem glo ev) = Some (tr', o')) ->
  end_state o' = Some s2 -> s' = s2.
Proof.
  intros uo bo wasm tbl Env Tgt f loc mem glo s' path ev d' Fu tr' o' s2 (d & fuel & tr & o & Em & Hend) HF Hend'.
  destruct (ended_not o s' Hend) as [N1 N2]. destruct (ended_not o' s2 Hend') as [N1' N2'].
  destruct (mfun_same uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel d' Fu path f _ tr o tr' o' Em N1 N2
              (HF Fu (Nat.le_refl Fu)) N1' N2') as [_ Eo].
  subst o'. rewrite Hend in Hend'. injection Hend' as E. exact E.
Qed.

Theorem module_calls_world : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os mem' glo' os',
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem' glo' os' ->
    forall L F, world B L F mem (u32 (glo gl)) os ->
    exists L' F', world B L' F' mem' (u32 (glo' gl)) os'.
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os mem' glo' os' Hc.
  induction Hc as
    [ | mem1 glo1 os1 cs f path loc ev s' r rest Hc IH Hm He Est Hcap Hsz Hal
      | mem1 glo1 os1 cs fs f dc ins cmp bal ra rb path loc ev s' r rest c Hc IH Hm Hcm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp ex dc g path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hfull Hlc Hcap65 Hal
      | mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hbelowd Hshort
          Hlc Hcap65 Hal
      | mem1 glo1 os1 fs f path loc ev s' r rest oa ob xs ys Hc IH Hm Hina Ea Hinb Eb He Est Hal
      | mem1 glo1 os1 path e n s' r rest Hc IH Hsh He Est Hal
      | mem1 glo1 os1 l bs Hc IH H100 Hend Hlen Hbs
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hout Hst
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst
      | mem1 glo1 os1 m' g' o bs' Hc IH Eg Ek Hin Hv Hout Hst Hlen' Hfit' Hbs'
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst Hone
      | mem1 glo1 os1 dc path loc ev s' o Hc IH Hd Hin Hv El He
      | mem1 glo1 os1 ic path loc ev s' o Hc IH Hi Hin Hv El Hmax He
      | mem1 glo1 os1 ic gi path loc ev s' Hc IH Hi Hfl Hbel He
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hfull Hal Hkept
      | mem1 glo1 os1 dc gd path loc ev s' o Hc IH Hd Hfl Hin Hv El Hkept He
      | mem1 glo1 os1 dc gd path loc ev s' Hc IH Hd Hfl Hbel He
      | mem1 glo1 os1 g' n c Hc IH Hcls Hfit Eg' Ek
      | mem1 glo1 os1 fr path loc ev s' o Hc IH Hfr Hin Hv El He
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hz Hout Hst
      | mem1 glo1 os1 m' g' Hc IH Hup Ek Hout Hst
      | m0 g0 os0 mem1 glo1 os1 m' g' Hc0 IH0 Hc IH Eg Ek Hout Hst ];
    intros L F W.
  - exists L, F. exact W.
  - (* the empty table *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_mnew_heap wasm cs f al Hm) as (ta' & gl' & Ta' & Hgl' & New).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (New uo bo tbl Env Tgt B L1 F1 path loc mem1 glo1 ev Hclz Inv Hcap Hsz Hov Hcl Hrm)
      as (c & r' & tr' & s2 & Fu & F' & HF & Sst & TInv & Ecap & Hc' & Hfit & _ & Inv' & _ & Hkeep & Hcn' & Hlow).
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF eq_refl) as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists (fun x => x = (u32 r', c) \/ L1 x), F'.
    refine (world_add B L1 _ F' mem1 _ _ os1 (OTab r' 0) Hos H12 Inv' (Hcn' Hcn) _ (fun x Hx => or_intror Hx)
              Hkeep Hlow).
    cbn [obj_ok]. exists c. split; [left; reflexivity |]. split; [exact TInv |]. rewrite Ecap. exact Hfit.
  - (* the put *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_put_live wasm cs fs f al dc ins cmp bal ra rb Hm Hcm) as (ta' & gl' & Ta' & Hgl' & Put).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    destruct (Hos _ Hin) as (ct & Hl & TInv & Hfit).
    destruct (Put uo bo tbl Env Tgt Hclz B L1 F1 ct (loc 0) mem1 c path loc glo1 ev
                (conj Inv (conj Hcn (conj Hl (conj TInv Hfit)))) eq_refl Hal)
      as (d' & tr' & s2 & Fu & r' & cr & L' & F' & HF & Sst & (Inv' & Hcn' & Hl' & TInv' & Hfit') & _ & Hstay
          & Hkeep & Hlow).
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF eq_refl) as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists L', F'.
    refine (world_step B L1 L' F' mem1 _ _ os1 (loc 0) ct (OTab r' (c + 1)) Hos H12 Inv' Hcn' _ Hstay Hkeep Hlow).
    cbn [obj_ok]. exists cr. split; [exact Hl' |]. split; [exact TInv' | exact Hfit'].
  - (* the push *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_push8_live wasm cs f al cp dc Hm) as (ta' & gl' & Ta' & Hgl' & Push).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    destruct (Hos _ Hin) as (cl & Hl & Hlen & Hfit & Hbs).
    destruct (Push uo bo tbl Env Tgt Hclz B L1 F1 cl (loc 0) bs mem1 path loc glo1 ev
                (conj Inv (conj Hcn (conj Hl (conj Hlen (conj Hfit Hbs))))) eq_refl Hal)
      as (d' & tr' & o' & s2 & Fu & r' & cr & L' & F' & HF & Hend' & Sst & (Inv' & Hcn' & Hl' & Hlen' & Hfit' & Hbs')
          & _ & Hstay & Hkeep & Hlow).
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists L', F'.
    refine (world_step B L1 L' F' mem1 _ _ os1 (loc 0) cl (OBytes r' (bs ++ le8 (loc 1))) Hos H12 Inv' Hcn' _ Hstay
              Hkeep Hlow).
    cbn [obj_ok]. exists cr. split; [exact Hl' |]. split; [exact Hlen' |]. split; [exact Hfit' | exact Hbs'].
  - (* the routine that keeps room *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_resv_live wasm cs f al cp ex dc g Hm) as (ta' & gl' & Ta' & Hgl' & Resv).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    destruct (Hos _ Hin) as (cl & Hl & Hlen & Hfit & Hbs).
    destruct (Resv uo bo tbl Env Tgt Hclz B L1 F1 cl (loc 0) bs mem1 path loc glo1 ev
                (conj Inv (conj Hcn (conj Hl (conj Hlen (conj Hfit Hbs))))) eq_refl Hal)
      as (d' & tr' & o' & s2 & Fu & r' & cr & L' & F' & HF & Hend' & Sst & (Inv' & Hcn' & Hl' & Hlen' & Hfit' & Hbs')
          & _ & Hstay & Hkeep & Hlow).
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists L', F'.
    refine (world_step B L1 L' F' mem1 _ _ os1 (loc 0) cl (OBytes r' bs) Hos H12 Inv' Hcn' _ Hstay Hkeep Hlow).
    cbn [obj_ok]. exists cr. split; [exact Hl' |]. split; [exact Hlen' |]. split; [exact Hfit' | exact Hbs'].
  - (* the push on a static list *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_push8_static_heap wasm cs f al cp dc Hm) as (ta' & gl' & gd' & Ta' & Hgl' & Fl' & Push).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    pose proof (floor_one wasm dc gd gd' Hfl Fl') as <-.
    destruct (Hos _ Hin) as (H100 & Hend & Hlen & Hbs).
    assert (Ul : u32 (p8_len mem1 (loc 0)) = Z.of_nat (length bs)) by (unfold p8_len; rewrite word_u32; exact Hlen).
    pose proof (eq_refl : M32 = 4294967296) as EM.
    pose proof Inv as (_ & HpB & HpM & _).
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (Push uo bo tbl Env Tgt Hclz B L1 F1 path loc mem1 glo1 ev Inv Hcn H100 Hl16
                ltac:(rewrite Ul; exact Hend) Hbelow Hfull ltac:(rewrite Ul; exact Hlc) Hcap65 Hov Hcl Hrm)
      as (c2 & r' & d' & tr' & s2 & Fu & F' & HF & Sst & R1 & R2 & R3 & Hc2 & Hfit2 & _ & Inv' & _ & Hkeep & Hcn'
          & Hlow).
    rewrite Ul in R1, R2, R3, Hfit2.
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF eq_refl) as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists (fun x => x = (u32 r', c2) \/ L1 x), F'.
    refine (world_add B L1 _ F' mem1 _ _ os1 (OBytes r' (bs ++ le8 (loc 1))) Hos H12 Inv' Hcn' _
              (fun x Hx => or_intror Hx) Hkeep Hlow).
    cbn [obj_ok]. exists c2. split; [left; reflexivity |].
    rewrite len_push. split; [rewrite R3; rewrite Z.mod_small by lia; lia |]. split; [lia |].
    rewrite <- len_push with (v := loc 1).
    exact (holds_push (cmem s') mem1 (u32 r') (u32 (loc 0)) bs (loc 1) R1 R2 Hbs).
  - (* the routine that keeps room, on a static list *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_resv_static_heap wasm cs f al cp ex dc g Hm) as (ta' & gl' & gd' & Ta' & Hgl' & Fl' & Resv).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    pose proof (floor_one wasm dc gd gd' Hfl Fl') as <-.
    destruct (Hos _ Hin) as (H100 & Hend & Hlen & Hbs).
    assert (Ul : u32 (rv_len mem1 (loc 0)) = Z.of_nat (length bs)) by (unfold rv_len; rewrite word_u32; exact Hlen).
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (Resv uo bo tbl Env Tgt Hclz B L1 F1 path loc mem1 glo1 ev Inv Hcn H100 Hl16
                ltac:(rewrite Ul; exact Hend) Hbelow Hbelowd Hshort ltac:(rewrite Ul; exact Hlc) Hcap65 Hov Hcl Hrm)
      as (c2 & r' & d' & tr' & s2 & Fu & F' & HF & Sst & R1 & R2 & Hc2 & Hfit2 & _ & Inv' & _ & Hkeep & Hcn' & Hlow).
    rewrite Ul in R1, R2, Hfit2.
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF eq_refl) as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists (fun x => x = (u32 r', c2) \/ L1 x), F'.
    refine (world_add B L1 _ F' mem1 _ _ os1 (OBytes r' bs) Hos H12 Inv' Hcn' _ (fun x Hx => or_intror Hx) Hkeep Hlow).
    cbn [obj_ok]. exists c2. split; [left; reflexivity |]. split; [exact R2 |]. split; [exact Hfit2 |].
    intros i Hi. rewrite R1 by lia. exact (Hbs i Hi).
  - (* the join *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_concat_heap wasm fs f al Hm) as (ta' & gl' & Ta' & Hgl' & Cat).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    destruct (obytes_readable B L1 mem1 oa (loc 0) xs (Hos _ Hina) Ea) as (Ra & Hlena & Hbsa).
    destruct (obytes_readable B L1 mem1 ob (loc 1) ys (Hos _ Hinb) Eb) as (Rb & Hlenb & Hbsb).
    assert (Ua : u32 (len_a loc mem1) = Z.of_nat (length xs))
      by (rewrite <- Hlena; exact (word_u32 mem1 (u32 (loc 0) + 4))).
    assert (Ub : u32 (len_b loc mem1) = Z.of_nat (length ys))
      by (rewrite <- Hlenb; exact (word_u32 mem1 (u32 (loc 1) + 4))).
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (Cat uo bo tbl Env Tgt Hclz B L1 F1 path loc mem1 glo1 ev Inv Ra Rb Hov Hcl Hrm)
      as (c2 & r' & tr' & s2 & Fu & F' & HF & Sst & R1 & R2 & Hc2 & Hfit2 & _ & Inv' & _ & Hkeep & Hcn' & Hlenw
          & Hlow).
    rewrite Ua in R1, R2, Hfit2, Hlenw. rewrite Ub in R2, Hfit2, Hlenw.
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF eq_refl) as <-.
    rewrite Sst in Est. injection Est as <- _.
    exists (fun x => x = (u32 r', c2) \/ L1 x), F'.
    refine (world_add B L1 _ F' mem1 _ _ os1 (OBytes r' (xs ++ ys)) Hos H12 Inv' (Hcn' Hcn) _
              (fun x Hx => or_intror Hx) Hkeep Hlow).
    cbn [obj_ok]. exists c2. split; [left; reflexivity |]. rewrite len_cat, Nat2Z.inj_add.
    split; [exact Hlenw |]. split; [lia |].
    rewrite <- len_cat.
    exact (holds_cat (cmem s') mem1 (u32 r') (u32 (loc 0)) (u32 (loc 1)) xs ys R1 R2 Hbsa Hbsb).
  - (* the allocator itself *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (alloc_heap_run wasm al Hsh) as (ta' & gl' & Ta' & Hgl' & Hrun).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    rewrite Ta in Ta'. injection Ta' as <-.
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (Hrun uo bo (Env (e :: path)) B L1 F1 mem1 glo1 n Hclz Inv Hov Hcl Hrm)
      as (c & r' & A & gA & F' & Hto & Hc' & Hn & Hup & Inv' & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
    destruct Hto as (fuel & tra & oa & sa & rest' & Ra & Tm & Out & Sa & EA & EgA & Fr).
    assert (He' : exec_s uo bo (tab (module_trees wasm)) Env 1 (e :: path) al (Env (e :: path)) fuel
                    (mkC (floc 1 [n]) [] mem1 glo1 0%nat) tra oa).
    { cbn [exec_s]. exists ta. split; [exact Ta |]. split; [exact Ra |].
      split; [intros q y _ _; apply agree_refl |].
      intros q x np nr y Hc0 Hy. exfalso. exact (Tm q x np nr y Hc0 Hy). }
    destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 (e :: path) al (Env (e :: path)) fuel _
                tra oa sa He' Out) as (Fu & HF).
    pose proof (ends_same uo bo wasm tbl Env Tgt al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat _ Fu tra oa sa
                  He HF (outst_end oa sa Out)) as E.
    subst sa. rewrite Sa in Est. injection Est as <- _. rewrite EA, EgA.
    pose proof Inv as (HB0 & _ & _ & Hib & _).
    pose proof Inv' as (_ & _ & _ & Hib' & _).
    destruct (Hib' (u32 r', c) (or_introl (or_introl eq_refl))) as (_ & Br & _). cbn [fst] in Br.
    pose proof (bsz_range c Hc') as Bc. pose proof (u32_in n) as Rn.
    assert (Hkeep : forall b a, L1 b -> fst b <= a < bend b -> A a = mem1 a).
    { intros b a Hb Ha. destruct (Hib b (or_introl Hb)) as (_ & Bb & _).
      pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob. unfold bend in Ha.
      apply HfrA; lia. }
    exists (fun x => x = (u32 r', c) \/ L1 x), F'.
    refine (world_add B L1 _ F' mem1 A _ os1 _ Hos H12 Inv'
              (counted_new B L1 F1 mem1 (u32 (glo1 gl)) A (u32 r') c Inv Hcn Hone Hkeep) _
              (fun x Hx => or_intror Hx) Hkeep _).
    + cbn [obj_ok]. exists c. split; [left; reflexivity |]. unfold bytes_at. rewrite len_map_seq.
      rewrite Z2Nat.id by lia. split; [exact HlenA |]. split; [lia |].
      intros i Hi. rewrite nth_map_seq by exact Hi. reflexivity.
    + intros x Hx Nh. apply HfrA; lia.
  - (* a static string taken into the list *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    exists L1, F1. split; [exact Inv |]. split; [exact Hcn |]. split; [exact H12 |].
    intros o [<- | Ho]; [| exact (Hos o Ho)].
    cbn [obj_ok]. split; [exact H100 |]. split; [exact Hend |]. split; [exact Hlen | exact Hbs].
  - (* code that keeps off the heap *)
    destruct (IH L F W) as (L1 & F1 & W1).
    exists L1, F1. rewrite Eg. exact (world_under B L1 F1 mem1 m' _ os1 W1 Hout Hst).
  - (* code that writes inside one object *)
    destruct (IH L F W) as (L1 & F1 & W1).
    destruct (obj_blk B L1 mem1 o (proj2 (proj2 (proj2 W1)) o Hin) Hv) as (cq & Hl0).
    destruct (world_code B L1 F1 mem1 m' _ os1 (optr o) cq W1 Hl0 Hout Hst) as (Inv' & Hcn' & H12' & Hos' & _).
    exists L1, F1. rewrite Eg. split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact H12' |].
    intros o' [<- | Ho']; [cbn [obj_ok optr]; exists cq; exact Hl0 | exact (Hos' o' Ho')].
  - (* the same, of bytes, and what they are after *)
    destruct (IH L F W) as (L1 & F1 & W1).
    destruct (obj_blk B L1 mem1 o (proj2 (proj2 (proj2 W1)) o Hin) Hv) as (cl & Hl0).
    destruct (world_code B L1 F1 mem1 m' _ os1 (optr o) cl W1 Hl0 Hout Hst) as (Inv' & Hcn' & H12' & Hos' & Ecap).
    exists L1, F1. rewrite Eg. split; [exact Inv' |]. split; [exact Hcn' |]. split; [exact H12' |].
    intros o' [<- | Ho]; [| exact (Hos' o' Ho)].
    cbn [obj_ok]. exists cl. split; [exact Hl0 |]. split; [exact Hlen' |]. split; [lia | exact Hbs'].
  - (* code that changes one object's count word *)
    destruct (IH L F W) as (L1 & F1 & W1).
    destruct (obj_blk B L1 mem1 o (proj2 (proj2 (proj2 W1)) o Hin) Hv) as (cq & Hl0).
    exists L1, F1. rewrite Eg. exact (world_count B L1 F1 mem1 m' _ os1 (optr o) cq W1 Hl0 Hout Hst Hone).
  - (* a block given up *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (obj_blk B L1 mem1 o (Hos o Hin) Hv) as (cq & Hl0).
    destruct (module_dec_heap wasm dc Hd) as (gd & _ & Dec).
    rewrite <- El in Hl0.
    destruct (Dec uo bo tbl Env Tgt Hclz B L1 F1 cq (u32 (glo1 gl)) path loc mem1 glo1 ev Inv Hcn Hl0)
      as (d' & tr' & o' & s2 & Fu & F' & HF & Hend' & Eg' & Inv' & Hcn' & _ & Hkeep & Hlow & _).
    pose proof (ends_same uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    exists (fun x => L1 x /\ (list_gone glo1 gd mem1 (loc 0) = true -> x <> (u32 (loc 0), cq))), F'.
    rewrite Eg'. rewrite <- El.
    refine (world_less B L1 _ F' mem1 _ _ os1 (loc 0) cq Hos H12 Inv' Hcn' _ Hkeep Hlow).
    intros x Hx Nx. split; [exact Hx | intros _; exact Nx].
  - (* a reference taken *)
    destruct (IH L F W) as (L1 & F1 & W1).
    pose proof W1 as (Inv & Hcn & H12 & Hos).
    destruct (obj_blk B L1 mem1 o (Hos o Hin) Hv) as (cq & Hl0).
    destruct (module_inc_heap wasm ic Hi) as (gi & _ & Inc).
    rewrite <- El in Hl0, Hmax.
    destruct (Inc uo bo tbl Env Tgt B L1 F1 cq (u32 (glo1 gl)) path loc mem1 glo1 ev Inv Hcn Hl0 Hmax)
      as (d' & tr' & o' & s2 & Fu & HF & Hend' & Eg' & _ & _ & Hfr & Hw).
    pose proof (ends_same uo bo wasm tbl Env Tgt ic loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    exists L1, F1. rewrite Eg'.
    refine (world_count B L1 F1 mem1 (cmem s') _ os1 (loc 0) cq W1 Hl0 _ _ _).
    + intros x _ Nx. exact (Hfr x Nx).
    + intros l bs x Hino Hx. apply Hfr.
      pose proof (Hos (OStat l bs) Hino) as Hst. cbn [obj_ok] in Hst. destruct Hst as (_ & Hend & _).
      pose proof Inv as (_ & _ & _ & Hib & _).
      destruct (Hib (u32 (loc 0), cq) (or_introl Hl0)) as (_ & B0 & _). cbn [fst snd] in B0. lia.
    + rewrite Hw. pose proof (Hcn _ Hl0) as H1. cbn [fst] in H1. destruct (rv_below glo1 gi (loc 0)); lia.
  - (* the same, under the floor: nothing written *)
    destruct (IH L F W) as (L1 & F1 & W1).
    destruct (module_inc_runs wasm ic Hi) as (gi' & Fl' & Runs).
    pose proof (floor_one wasm ic gi' gi Fl' Hfl) as ->.
    destruct (Runs uo bo tbl Env Tgt path loc mem1 glo1 ev) as (d' & tr' & o' & s2 & Fu & HF & Hend' & Eg' & Em').
    pose proof (ends_same uo bo wasm tbl Env Tgt ic loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    exists L1, F1. rewrite Eg', Em'. unfold inc_end. rewrite Hbel. exact W1.
  - (* the push that leaves the old list an object *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (module_push8_kept wasm cs f al cp dc Hm) as (ta' & gl' & gd' & Ta' & Hgl' & Fl' & Push).
    pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
    pose proof (floor_one wasm dc gd' gd Fl' Hfl) as ->.
    destruct (Hos _ Hin) as (cl & Hl & Hlen & Hfit & Hbs).
    destruct Hal as (Hov & Hcl & Hrm).
    destruct (Push uo bo tbl Env Tgt Hclz B L1 F1 cl (loc 0) bs mem1 path loc glo1 ev
                (conj Inv (conj Hcn (conj Hl (conj Hlen (conj Hfit Hbs))))) eq_refl Hfull Hov Hcl Hrm)
      as (d' & tr' & o' & s2 & Fu & r' & cr & L' & F' & HF & Hend' & Sst & (Inv' & Hcn' & Hl' & Hlen' & Hfit' & Hbs')
          & Hk & Hlow).
    pose proof (ends_same uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    rewrite Sst in Est. injection Est as <- _.
    destruct (Hk Hkept) as [Hsub Hpast].
    exists L', F'.
    refine (world_add_past B L1 L' F' mem1 _ _ os1 (OBytes r' (bs ++ le8 (loc 1))) Hos H12 Inv' Hcn' _ Hsub Hpast
              Hlow).
    cbn [obj_ok]. exists cr. split; [exact Hl' |]. split; [exact Hlen' |]. split; [exact Hfit' | exact Hbs'].
  - (* a block given up that stays live: the object stays *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (obj_blk B L1 mem1 o (Hos o Hin) Hv) as (cq & Hl0).
    destruct (module_dec_heap wasm dc Hd) as (gd' & Fl' & Dec).
    pose proof (floor_one wasm dc gd' gd Fl' Hfl) as ->.
    rewrite <- El in Hl0.
    destruct (Dec uo bo tbl Env Tgt Hclz B L1 F1 cq (u32 (glo1 gl)) path loc mem1 glo1 ev Inv Hcn Hl0)
      as (d' & tr' & o' & s2 & Fu & F' & HF & Hend' & Eg' & Inv' & Hcn' & Hst & Hkeep & Hlow & _).
    pose proof (ends_same uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    destruct (Hst Hkept) as [Hpast _].
    pose proof Inv as (_ & _ & _ & Hib & Hoff & _).
    destruct (Hib (u32 (loc 0), cq) (or_introl Hl0)) as (Hct & _ & _). cbn [snd] in Hct.
    pose proof (bsz_range cq Hct) as Bt.
    exists (fun x => L1 x /\ (list_gone glo1 gd mem1 (loc 0) = true -> x <> (u32 (loc 0), cq))), F'.
    rewrite Eg'.
    refine (world_past B L1 _ F' mem1 _ _ os1 Hos H12 Inv' Hcn' _ _ Hlow).
    + intros x Hx. split; [exact Hx |]. rewrite Hkept. intros E. discriminate E.
    + intros b a Hb Ha.
      destruct (Hoff b (u32 (loc 0), cq) (or_introl Hb) (or_introl Hl0)) as [E | O].
      * subst b. unfold bend in Ha. cbn [fst snd] in Ha. apply Hpast. lia.
      * assert (Nb : b <> (u32 (loc 0), cq)).
        { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
        apply (Hkeep b a Hb Nb). lia.
  - (* a block under the floor given up: nothing written *)
    destruct (IH L F W) as (L1 & F1 & W1).
    destruct (module_dec_below wasm dc Hd) as (gd' & Fl' & Runs).
    pose proof (floor_one wasm dc gd' gd Fl' Hfl) as ->.
    destruct (Runs uo bo tbl Env Tgt path loc mem1 glo1 ev Hbel) as (d' & tr' & o' & s2 & Fu & HF & Hend' & Eg' & Em').
    pose proof (ends_same uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    exists L1, F1. rewrite Eg', Em'. exact W1.
  - (* a block taken at the frontier by code *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    set (p := u32 (glo1 gl)) in *.
    destruct (heap_bump B L1 F1 mem1 p n c Inv Hcls Hfit) as [Inv' Hbelow].
    pose proof Inv as (HB & Hp1 & _ & Hin & _).
    pose proof (bsz_range c Hcls) as Bc.
    assert (Ep : u32 (g' gl) = p + bsz c) by (rewrite Eg'; apply u32_id; lia).
    assert (Hout : forall x, ~ (p <= x < p + 12) -> bump_mem mem1 p n c x = mem1 x).
    { intros x Hx. unfold bump_mem. rewrite !stored_out by lia. reflexivity. }
    assert (Hfar : forall b, L1 b -> fst b + 16 <= p).
    { intros b Hb. destruct (Hin b (or_introl Hb)) as (Hc' & _ & _). pose proof (bsz_range _ Hc') as Bb.
      pose proof (Hbelow b Hb) as Eb. unfold bend in Eb. lia. }
    exists (fun x => x = (p, c) \/ L1 x), F1. rewrite Ep.
    refine (world_add B L1 _ F1 mem1 _ _ os1 (OBlk p) Hos H12 Inv' _ _ _ _ _).
    + intros b [-> | Hb].
      * cbn [fst]. unfold bump_mem. rewrite word_keep by lia. rewrite word_keep by lia.
        rewrite word_set by (unfold M32; lia). lia.
      * rewrite bump_word_out; [exact (Hcn b Hb) |]. left. pose proof (Hfar b Hb). lia.
    + cbn [obj_ok]. exists c. left. unfold p. rewrite (u32_id _ (u32_in (glo1 gl))). reflexivity.
    + intros x Hx. right. exact Hx.
    + intros b a Hb Ha. apply Hout. pose proof (Hbelow b Hb). lia.
    + intros x Hx _. apply Hout. lia.
  - (* a block freed by a direct call of the free routine *)
    destruct (IH L F W) as (L1 & F1 & Inv & Hcn & H12 & Hos).
    destruct (obj_blk B L1 mem1 o (Hos o Hin) Hv) as (cq & Hl0).
    rewrite <- El in Hl0.
    destruct (module_free_heap wasm fr Hfr uo bo tbl Env Tgt Hclz B L1 F1 cq (u32 (glo1 gl)) path loc mem1 glo1 ev
                Inv Hl0) as (tr' & o' & s2 & Fu & HF & Hend' & Eg' & Em' & Inv').
    pose proof (ends_same uo bo wasm tbl Env Tgt fr loc mem1 glo1 s' path ev _ Fu tr' _ s2 He HF Hend') as <-.
    destruct (module_free_frame B L1 F1 mem1 (u32 (glo1 gl)) (loc 0) cq Inv Hl0) as (Hkeep & Hlow & _).
    pose proof Inv as (_ & _ & _ & Hib & _).
    exists (fun x => L1 x /\ x <> (u32 (loc 0), cq)), (fset F1 cq (u32 (loc 0) :: F1 cq)).
    rewrite Eg'. rewrite <- El.
    refine (world_less B L1 _ _ mem1 _ _ os1 (loc 0) cq Hos H12 Inv' _ _ _ _).
    + intros b [Hb Nb]. rewrite Em'. rewrite (word_ext _ mem1 (fst b)); [exact (Hcn b Hb) |].
      intros x Hx. apply (Hkeep b x Hb Nb).
      destruct (Hib b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range _ Cb) as Sb. unfold bend. lia.
    + intros x Hx Nx. split; [exact Hx | exact Nx].
    + intros b a Hb Nb Ha. rewrite Em'. exact (Hkeep b a Hb Nb Ha).
    + intros x Hx Nh. rewrite Em'. exact (Hlow x Hx Nh).
  - (* the free lists forgotten *)
    destruct (IH L F W) as (L1 & F1 & W1).
    exists L1, (fun _ => []). rewrite Eg. exact (world_forget B L1 F1 mem1 m' _ os1 W1 Hz Hout Hst).
  - (* the frontier moved on, no block made *)
    destruct (IH L F W) as (L1 & F1 & W1).
    exists L1, F1.
    rewrite (u32_id (g' gl)) by (pose proof (u32_in (glo1 gl)); lia).
    apply (world_raise B L1 F1 m' (u32 (glo1 gl)) (g' gl) os1); [| exact Hup].
    exact (world_under B L1 F1 mem1 m' _ os1 W1 Hout Hst).
  - (* back to a state a chain comes to: that state's world, read of the memory left *)
    destruct (IH0 L F W) as (L0 & F0 & W0).
    exists L0, F0. rewrite Eg. exact (world_under B L0 F0 m0 m' _ os0 W0 Hout Hst).
Qed.

(* ══ THE FLOOR IS ONE NUMBER ════════════════════════════════════════════ *)

(* A step that is the module's own execution keeps a global no body sets
   (GuardPartGloModule.v). *)
Lemma ends_keeps_global : forall uo bo wasm tbl Env Tgt g f loc m G s' path ev,
  never_sets (module_trees wasm) g = true ->
  ends uo bo wasm tbl Env Tgt f loc m G s' path ev -> cglo s' g = G g.
Proof.
  intros uo bo wasm tbl Env Tgt g f loc m G s' path ev Hn (d & fuel & tr & o & Em & Hend).
  exact (module_keeps_global wasm g Hn uo bo tbl Env Tgt d fuel path f _ tr o s' Em Hend).
Qed.

(* After any chain of steps such a global is what the chain started with: a
   routine's step is the module's own execution, a step of other code is
   asked to keep it, and taking a static string into the list runs nothing. *)
Theorem calls_keep_global : forall uo bo wasm tbl Env Tgt al gl B g,
  never_sets (module_trees wasm) g = true ->
  forall mem glo os mem' glo' os',
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem' glo' os' -> glo' g = glo g.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B g Hn mem glo os mem' glo' os' Hc.
  pose proof (ends_keeps_global uo bo wasm tbl Env Tgt g) as K.
  induction Hc as
    [ | mem1 glo1 os1 cs f path loc ev s' r rest Hc IH Hm He Est Hcap Hsz Hal
      | mem1 glo1 os1 cs fs f dc ins cmp bal ra rb path loc ev s' r rest c Hc IH Hm Hcm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp ex dc g0 path loc ev s' r rest bs Hc IH Hm Hin He Est Hal
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hfull Hlc Hcap65 Hal
      | mem1 glo1 os1 cs f cp ex dc g0 gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hl16 Hbelow Hbelowd Hshort
          Hlc Hcap65 Hal
      | mem1 glo1 os1 fs f path loc ev s' r rest oa ob xs ys Hc IH Hm Hina Ea Hinb Eb He Est Hal
      | mem1 glo1 os1 path e n s' r rest Hc IH Hsh He Est Hal
      | mem1 glo1 os1 l bs Hc IH H100 Hend Hlen Hbs
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hout Hst
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst
      | mem1 glo1 os1 m' g' o bs' Hc IH Eg Ek Hin Hv Hout Hst Hlen' Hfit' Hbs'
      | mem1 glo1 os1 m' g' o Hc IH Eg Ek Hin Hv Hout Hst Hone
      | mem1 glo1 os1 dc path loc ev s' o Hc IH Hd Hin Hv El He
      | mem1 glo1 os1 ic path loc ev s' o Hc IH Hi Hin Hv El Hmax He
      | mem1 glo1 os1 ic gi path loc ev s' Hc IH Hi Hfl Hbel He
      | mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc IH Hm Hfl Hin He Est Hfull Hal Hkept
      | mem1 glo1 os1 dc gd path loc ev s' o Hc IH Hd Hfl Hin Hv El Hkept He
      | mem1 glo1 os1 dc gd path loc ev s' Hc IH Hd Hfl Hbel He
      | mem1 glo1 os1 g' n c Hc IH Hcls Hfit Eg' Ek
      | mem1 glo1 os1 fr path loc ev s' o Hc IH Hfr Hin Hv El He
      | mem1 glo1 os1 m' g' Hc IH Eg Ek Hz Hout Hst
      | mem1 glo1 os1 m' g' Hc IH Hup Ek Hout Hst
      | m0 g0 os0 mem1 glo1 os1 m' g' Hc0 IH0 Hc IH Eg Ek Hout Hst ].
  - reflexivity.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (K _ _ _ _ _ _ _ Hn He). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (Ek g Hn). exact IH.
  - rewrite (Ek g Hn). exact IH.
Qed.

(* What a routine reads of its floor is of that one global. *)
Lemma floor_same : forall (G G' : Z -> Z) g, G' g = G g ->
  (forall l, rv_below G' g l = rv_below G g l) /\ (forall m l, list_gone G' g m l = list_gone G g m l).
Proof.
  intros G G' g E. split; intros; unfold list_gone, rv_below; rewrite E; reflexivity.
Qed.

(* The kernel's check of a floor (GuardPartGloModule.v's `floor_fixed`: no
   body sets the global, and it starts as a constant between 0 and `top`)
   makes the test of a pointer against it, in globals that hold that constant,
   a comparison with the constant. *)
Lemma floor_at_start : forall wasm gd top, floor_fixed wasm gd top = true ->
  exists v, module_global wasm gd = Some v /\ 0 <= v <= top /\ never_sets (module_trees wasm) gd = true
    /\ forall (glo : Z -> Z) l, glo gd = v -> rv_below glo gd l = (u32 l <? u32 v).
Proof.
  intros wasm gd top H. pose proof H as H'. unfold floor_fixed in H'. apply andb_true_iff in H'.
  destruct H' as [Hn _].
  destruct (proj1 (floor_fixed_keeps wasm gd top H)) as (v & Ev & Hv).
  exists v. split; [exact Ev |]. split; [exact Hv |]. split; [exact Hn |].
  intros glo l E. unfold rv_below. rewrite E. reflexivity.
Qed.

Section Floor.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable wasm : list Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Variable al gl : Z.
Variable B : Z.
Variable mem glo : Z -> Z.
Variable os : list obj.

(* The six steps that read a floor, the floor read OF THE GLOBALS THE CHAIN
   STARTED WITH (`glo`), where no body of the module sets that global. *)

Theorem calls_push_static : forall mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) -> floor_of wasm dc gd ->
  never_sets (module_trees wasm) gd = true ->
  In (OStat (loc 0) bs) os1 ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
  u32 (loc 0) + 16 <= B -> rv_below glo gd (loc 0) = true ->
  p8_full mem1 (loc 0) = true ->
  Z.of_nat (length bs) <= p8_cap mem1 (loc 0) -> p8_cap mem1 (loc 0) <= 65524 ->
  al_ok uo Env gl path ev mem1 glo1 (p8_newcap mem1 (loc 0)) ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBytes r (bs ++ le8 (loc 1)) :: os1).
Proof.
  intros mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc Hm Hfl Hn Hin He Est Hl16 Hbel Hfull Hlc Hcap Hal.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gd Hn mem glo os mem1 glo1 os1 Hc) as E.
  refine (CFPushS uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs
            Hc Hm Hfl Hin He Est Hl16 _ Hfull Hlc Hcap Hal).
  rewrite (proj1 (floor_same glo glo1 gd E)). exact Hbel.
Qed.

Theorem calls_resv_static : forall mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest bs,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) -> floor_of wasm dc gd ->
  never_sets (module_trees wasm) g = true -> never_sets (module_trees wasm) gd = true ->
  In (OStat (loc 0) bs) os1 ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
  u32 (loc 0) + 16 <= B -> rv_below glo g (loc 0) = true -> rv_below glo gd (loc 0) = true ->
  rv_short mem1 (loc 0) (loc 1) = true ->
  Z.of_nat (length bs) <= rv_cap mem1 (loc 0) -> rv_cap mem1 (loc 0) <= 65524 ->
  al_ok uo Env gl path ev mem1 glo1 (rv_newcap mem1 (loc 0) (loc 1)) ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBytes r bs :: os1).
Proof.
  intros mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest bs Hc Hm Hfl Hng Hn Hin He Est Hl16 Hbelg Hbel
         Hshort Hlc Hcap Hal.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gd Hn mem glo os mem1 glo1 os1 Hc) as E.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B g Hng mem glo os mem1 glo1 os1 Hc) as Eg.
  refine (CFResvS uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 cs f cp ex dc g gd path loc ev s' r rest
            bs Hc Hm Hfl Hin He Est Hl16 _ _ Hshort Hlc Hcap Hal).
  - rewrite (proj1 (floor_same glo glo1 g Eg)). exact Hbelg.
  - rewrite (proj1 (floor_same glo glo1 gd E)). exact Hbel.
Qed.

Theorem calls_inc_static : forall mem1 glo1 os1 ic gi path loc ev s',
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  inc_shape (module_trees wasm) ic = true -> floor_of wasm ic gi ->
  never_sets (module_trees wasm) gi = true -> rv_below glo gi (loc 0) = true ->
  ends uo bo wasm tbl Env Tgt ic loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros mem1 glo1 os1 ic gi path loc ev s' Hc Hi Hfl Hn Hbel He.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gi Hn mem glo os mem1 glo1 os1 Hc) as E.
  refine (CFIncS uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ic gi path loc ev s' Hc Hi Hfl _ He).
  rewrite (proj1 (floor_same glo glo1 gi E)). exact Hbel.
Qed.

Theorem calls_drop_static : forall mem1 glo1 os1 dc gd path loc ev s',
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  dec_shape (module_trees wasm) dc = true -> floor_of wasm dc gd ->
  never_sets (module_trees wasm) gd = true -> rv_below glo gd (loc 0) = true ->
  ends uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros mem1 glo1 os1 dc gd path loc ev s' Hc Hd Hfl Hn Hbel He.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gd Hn mem glo os mem1 glo1 os1 Hc) as E.
  refine (CFDropS uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 dc gd path loc ev s' Hc Hd Hfl _ He).
  rewrite (proj1 (floor_same glo glo1 gd E)). exact Hbel.
Qed.

Theorem calls_push_kept : forall mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) -> floor_of wasm dc gd ->
  never_sets (module_trees wasm) gd = true ->
  In (OBytes (loc 0) bs) os1 ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev -> cstk s' = r :: rest ->
  p8_full mem1 (loc 0) = true -> al_ok uo Env gl path ev mem1 glo1 (p8_newcap mem1 (loc 0)) ->
  list_gone glo gd mem1 (loc 0) = false ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBytes r (bs ++ le8 (loc 1)) :: os1).
Proof.
  intros mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs Hc Hm Hfl Hn Hin He Est Hfull Hal Hkept.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gd Hn mem glo os mem1 glo1 os1 Hc) as E.
  pose proof (ends_keeps_global uo bo wasm tbl Env Tgt gd f loc mem1 glo1 s' path ev Hn He) as E'.
  rewrite E in E'.
  refine (CFPushKept uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 cs f cp dc gd path loc ev s' r rest bs
            Hc Hm Hfl Hin He Est Hfull Hal _).
  rewrite (proj2 (floor_same glo (cglo s') gd E')). exact Hkept.
Qed.

Theorem calls_drop_kept : forall mem1 glo1 os1 dc gd path loc ev s' o,
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  dec_shape (module_trees wasm) dc = true -> floor_of wasm dc gd ->
  never_sets (module_trees wasm) gd = true ->
  In o os1 -> olive o = true -> loc 0 = optr o ->
  list_gone glo gd mem1 (loc 0) = false ->
  ends uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros mem1 glo1 os1 dc gd path loc ev s' o Hc Hd Hfl Hn Hin Hv El Hkept He.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gd Hn mem glo os mem1 glo1 os1 Hc) as E.
  refine (CFDropKept uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 dc gd path loc ev s' o Hc Hd Hfl Hin Hv
            El _ He).
  rewrite (proj2 (floor_same glo glo1 gd E)). exact Hkept.
Qed.

End Floor.

(* ══ FROM THE MODULE'S START ═══════════════════════════════════════════ *)

Theorem module_start_calls_world : forall wasm al,
  start_ok wasm al = true ->
  exists gl H0 segs, module_global wasm gl = Some H0 /\ module_segs wasm = Some segs /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall glo, glo gl = H0 ->
  forall mem' glo' os',
    calls_from uo bo wasm tbl Env Tgt al gl H0 (lay (fun _ => 0) segs) glo [] mem' glo' os' ->
    exists L' F', world H0 L' F' mem' (u32 (glo' gl)) os'.
Proof.
  intros wasm al Hs.
  destruct (module_heap_start wasm al Hs) as (ta & gl & H0 & segs & Ta & Hgl & Hg & Hsg & Inv & Hcn & Hz & _).
  exists gl, H0, segs. split; [exact Hg |]. split; [exact Hsg |].
  intros uo bo tbl Env Tgt Hclz glo Eg mem' glo' os' Hc.
  pose proof Inv as (HB0 & _ & HM & _).
  assert (Up : u32 (glo gl) = H0) by (rewrite Eg; apply u32_id; lia).
  rewrite <- Up in Inv at 2.
  apply (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz H0 _ _ _ _ _ _ Hc (fun _ => False)
           (fun _ => [])).
  split; [exact Inv |]. split; [exact Hcn |].
  split; [rewrite (word_ext _ (fun _ => 0) 12); [reflexivity | intros x Hx; apply Hz; lia] |].
  intros o [].
Qed.

Print Assumptions tab_inv_ext.
Print Assumptions obj_ext.
Print Assumptions low12.
Print Assumptions world_off.
Print Assumptions world_under.
Print Assumptions world_code.
Print Assumptions world_count.
Print Assumptions world_past.
Print Assumptions world_add_past.
Print Assumptions nth_map_seq.
Print Assumptions holds_cat.
Print Assumptions module_calls_world.
Print Assumptions ends_keeps_global.
Print Assumptions calls_keep_global.
Print Assumptions calls_trans.
Print Assumptions floor_same.
Print Assumptions floor_at_start.
Print Assumptions calls_push_static.
Print Assumptions calls_resv_static.
Print Assumptions calls_inc_static.
Print Assumptions calls_drop_static.
Print Assumptions calls_push_kept.
Print Assumptions calls_drop_kept.
Print Assumptions module_start_calls_world.
