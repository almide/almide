(* Almide trust spine — the heap a module STARTS with is in the invariant.

   GuardPartHeapSeq.v's `heap_empty` says there is a heap the invariant
   holds of (no block live, the list heads zero, the frontier at the base),
   and left unsaid that a module's memory at its start is one: that is of
   the data segments and of the frontier global's initial value. Here both
   are read from the module's own bytes:

     data_section   the data section's entries, each an active segment of
                    memory 0 at a constant offset (`0x00 ; i32.const z ; end`
                    and its bytes). Any other entry (a passive segment, a
                    memory index, an offset that is not a constant): the
                    section is not read.
     lay            the memory the segments leave, laid in order on zeroes.
     starts_ok      the list the kernel is asked, one row a function named
                    as an allocator; `starts_ok_sound`: a row `true` is
                    `start_ok` of that function.
     start_ok       what the kernel computes of a module and its allocator:
                    the allocator's tree is the proven one, the global its
                    tree reads first starts as a constant `H0` (GuardFunction
                    .v's `module_global`) with 100 <= H0 < 2^32, `H0` is
                    within the pages the module's memory starts with
                    (`start_pages`), every segment lies at or above 100
                    and ends at or below `H0`, and THE MODULE HAS NO START
                    FUNCTION (`no_start`: no section 8) -- so instantiating
                    it runs no code of its own before the first call from
                    outside. (Its memory is its own: `start_pages` reads the
                    memory section, which a module that imports its memory
                    has not.)
     rooms_at_start a number and no statement: the bytes from `H0` to the
                    end of those pages -- what the allocator hands out
                    before it must grow memory.

     module_heap_start
                    of such a module: the memory its segments leave is a
                    heap in the invariant with base and frontier `H0`, no
                    block live and every list empty; no segment has a byte
                    at or above `H0` or under 100; `H0`, and so every
                    segment, lies within the pages the memory starts with.
     module_start_new_heap
                    so the routine that makes an empty table runs from that
                    memory with the globals as the module starts them
                    (GuardPartHeapNew.v's premises on the heap are theorems
                    here), and the table is the one live block.
     module_start_puts_live
                    FROM THE MODULE'S START, ONE STATEMENT: the routine that
                    makes an empty table run from that memory, and after it
                    any number of puts the module's own execution makes one
                    after another (GuardPartHeapSeq.v's `puts_from`): the
                    table answered last is a live table with as many keys as
                    puts, in a heap in the invariant whose base is `H0`. No
                    premise on the heap is left: only the allocator's at
                    each step that takes a block (`al_room`: room below the
                    memory's end, or the environment's answer to
                    `memory.grow`), and `i32.clz`.

   NOT SAID: that a run of the module comes to the routine with the heap
   still so (the code between the start and the routine is no theorem's:
   GuardPartHeapWorld.v goes from this start through calls of the routines
   and code of three kinds, each taken as a step given);
   that instantiating the module leaves this memory (the reference run has
   no size of memory: that the segments lie within the starting pages, and
   that there is no start function, are computed here and used by no
   theorem -- they are what an engine's instantiation is trusted on); a
   module whose frontier global is set by code and not by a constant. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv
  GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc
  GuardPartHeapNew GuardPartHeapSeq.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE DATA SECTION ══════════════════════════════════════════════════ *)

(* The entries: `0x00`, `i32.const z`, `end`, a length and that many bytes.
   Each as the offset (a 32-bit number) and the bytes. *)
Fixpoint data_entries (n : nat) (bs : list Z) : option (list (Z * list Z)) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match bs with
      | 0 :: 65 :: r =>
          match sleb 5 r with
          | Some (z, 11 :: r1) =>
              match uleb 5 r1 with
              | Some (len, r2) =>
                  match sized len r2 with
                  | Some m =>
                      match take m r2 with
                      | Some (content, r3) =>
                          match data_entries k r3 with
                          | Some l => Some ((z mod M32, content) :: l)
                          | None => None
                          end
                      | None => None
                      end
                  | None => None
                  end
              | None => None
              end
          | _ => None
          end
      | _ => None
      end
  end.

Definition data_section (bs : list Z) : option (list (Z * list Z)) :=
  match bs with
  | [] => Some []
  | _ =>
      match uleb 5 bs with
      | Some (n, r) => match sized n r with Some k => data_entries k r | None => None end
      | None => None
      end
  end.

Definition module_segs (wasm : list Z) : option (list (Z * list Z)) :=
  match module_sections wasm with
  | Some ss => data_section (section_of 11 ss)
  | None => None
  end.

(* The memory the segments leave, laid in order on `m`: a later segment's
   byte over an earlier one's. *)
Fixpoint lay (m : Z -> Z) (segs : list (Z * list Z)) : Z -> Z :=
  match segs with
  | [] => m
  | s :: r =>
      lay (fun x => if (fst s <=? x) && (x <? fst s + Z.of_nat (length (snd s)))
                    then nth (Z.to_nat (x - fst s)) (snd s) 0 else m x) r
  end.

Lemma lay_out : forall segs m x,
  (forall s, In s segs -> x < fst s \/ fst s + Z.of_nat (length (snd s)) <= x) ->
  lay m segs x = m x.
Proof.
  induction segs as [| s r IH]; intros m x H; [reflexivity |].
  cbn [lay]. rewrite IH by (intros s' Hs'; apply H; right; exact Hs').
  destruct (H s (or_introl eq_refl)) as [Hl | Hr].
  - replace (fst s <=? x) with false by (symmetry; apply Z.leb_gt; exact Hl). reflexivity.
  - replace (x <? fst s + Z.of_nat (length (snd s))) with false by (symmetry; apply Z.ltb_ge; exact Hr).
    rewrite andb_false_r. reflexivity.
Qed.

(* Every segment at or above 100 and ending at or below `H0`. *)
Definition segs_clear (H0 : Z) (segs : list (Z * list Z)) : bool :=
  forallb (fun s => (100 <=? fst s) && (fst s + Z.of_nat (length (snd s)) <=? H0)) segs.

Lemma segs_clear_out : forall H0 segs x, segs_clear H0 segs = true -> x < 100 \/ H0 <= x ->
  lay (fun _ => 0) segs x = 0.
Proof.
  intros H0 segs x Hc Hx. rewrite lay_out; [reflexivity |].
  intros s Hs. unfold segs_clear in Hc. rewrite forallb_forall in Hc. specialize (Hc s Hs).
  apply andb_true_iff in Hc. destruct Hc as [H1 H2]. apply Z.leb_le in H1. apply Z.leb_le in H2. lia.
Qed.

(* ══ THE MODULE'S START ════════════════════════════════════════════════ *)

(* The pages the module's one memory starts with: the first limits of the
   memory section (one memory, its flag 0 or 1: GuardFunction.v's
   `declared_memory`). *)
Definition start_pages (wasm : list Z) : option Z :=
  match module_sections wasm with
  | Some ss =>
      match section_of 5 ss with
      | 1 :: flag :: r =>
          if (flag =? 0) || (flag =? 1)
          then match uleb 5 r with Some (mn, _) => Some mn | None => None end
          else None
      | _ => None
      end
  | None => None
  end.

(* No start function: the module has no section 8 (a start section holds a
   function's number, so its bytes are not empty). *)
Definition no_start (wasm : list Z) : bool :=
  match module_sections wasm with
  | Some ss => match section_of 8 ss with [] => true | _ => false end
  | None => false
  end.

Definition start_ok_mt (MT : list (Z * list node)) (wasm : list Z) (al : Z) : bool :=
  alloc_shape MT al
  && no_start wasm
  && match tab MT al with
     | Some ta =>
         match first_gget ta with
         | Some gl =>
             match module_global wasm gl, module_segs wasm, start_pages wasm with
             | Some H0, Some segs, Some pg =>
                 (100 <=? H0) && (H0 <? M32) && (H0 <=? pg * 65536) && segs_clear H0 segs
             | _, _, _ => false
             end
         | None => false
         end
     | None => false
     end.

Definition start_ok (wasm : list Z) (al : Z) : bool := start_ok_mt (module_trees wasm) wasm al.

(* The list the kernel is asked: each function named as an allocator, with
   the answer. The module's trees are handed in (GuardPartOnce.v reads them
   once for every list). *)
Definition starts_of (MT : list (Z * list node)) (wasm : list Z) (als : list Z) : list (Z * bool) :=
  map (fun al => (al, start_ok_mt MT wasm al)) als.

Definition starts_ok (wasm : list Z) (als : list Z) : list (Z * bool) := starts_of (module_trees wasm) wasm als.

(* The bytes from the frontier's start to the end of the memory the module
   starts with: what the allocator hands out before it must grow memory
   (and the theorems of the grown heap begin). -1: not read. *)
Definition start_room_mt (MT : list (Z * list node)) (wasm : list Z) (al : Z) : Z :=
  match tab MT al with
  | Some ta =>
      match first_gget ta with
      | Some gl =>
          match module_global wasm gl, start_pages wasm with
          | Some H0, Some pg => pg * 65536 - H0
          | _, _ => -1
          end
      | None => -1
      end
  | None => -1
  end.

Definition rooms_at_start (MT : list (Z * list node)) (wasm : list Z) (als : list Z) : list (Z * Z) :=
  map (fun al => (al, start_room_mt MT wasm al)) als.

Lemma starts_ok_sound : forall wasm als al, In (al, true) (starts_ok wasm als) -> start_ok wasm al = true.
Proof.
  intros wasm als al H. unfold starts_ok, starts_of in H. apply in_map_iff in H.
  destruct H as (al' & E & _). injection E as -> E. exact E.
Qed.

Lemma start_ok_parts : forall wasm al, start_ok wasm al = true ->
  alloc_shape (module_trees wasm) al = true
  /\ exists ta gl H0 segs,
       tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl
       /\ module_global wasm gl = Some H0 /\ module_segs wasm = Some segs
       /\ 100 <= H0 < M32 /\ segs_clear H0 segs = true
       /\ exists pg, start_pages wasm = Some pg /\ H0 <= pg * 65536.
Proof.
  intros wasm al H. unfold start_ok, start_ok_mt in H. apply andb_true_iff in H. destruct H as [Ha H].
  apply andb_true_iff in Ha. destruct Ha as [Ha _].
  split; [exact Ha |].
  destruct (tab (module_trees wasm) al) as [ta |] eqn:Ta; [| discriminate H].
  destruct (first_gget ta) as [gl |] eqn:Hgl; [| discriminate H].
  destruct (module_global wasm gl) as [H0 |] eqn:Hg; [| discriminate H].
  destruct (module_segs wasm) as [segs |] eqn:Hs; [| discriminate H].
  destruct (start_pages wasm) as [pg |] eqn:Hp; [| discriminate H].
  apply andb_true_iff in H. destruct H as [H Hc]. apply andb_true_iff in H. destruct H as [H H3].
  apply andb_true_iff in H. destruct H as [H1 H2].
  apply Z.leb_le in H1. apply Z.ltb_lt in H2. apply Z.leb_le in H3.
  exists ta, gl, H0, segs.
  split; [reflexivity |]. split; [exact Hgl |]. split; [exact Hg |]. split; [reflexivity |].
  split; [split; [exact H1 | exact H2] |]. split; [exact Hc |].
  exists pg. split; [reflexivity | exact H3].
Qed.

Lemma start_ok_no_start : forall wasm al, start_ok wasm al = true -> no_start wasm = true.
Proof.
  intros wasm al H. unfold start_ok, start_ok_mt in H. apply andb_true_iff in H. destruct H as [Ha _].
  apply andb_true_iff in Ha. exact (proj2 Ha).
Qed.

(* The example module of GuardPartInc.v's kind, with and without a start
   section, as the kernel reads them: one function `(func)` of no
   instruction, and `(start 0)`. *)
Example ex_no_start : no_start [0; 97; 115; 109; 1; 0; 0; 0; 1; 4; 1; 96; 0; 0; 3; 2; 1; 0; 10; 4; 1; 2; 0; 11] = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_has_start :
  no_start [0; 97; 115; 109; 1; 0; 0; 0; 1; 4; 1; 96; 0; 0; 3; 2; 1; 0; 8; 1; 0; 10; 4; 1; 2; 0; 11] = false.
Proof. vm_compute. reflexivity. Qed.

Theorem module_heap_start : forall wasm al, start_ok wasm al = true ->
  exists ta gl H0 segs,
    tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl
    /\ module_global wasm gl = Some H0 /\ module_segs wasm = Some segs
    /\ heap_inv H0 (fun _ => False) (fun _ => []) (lay (fun _ => 0) segs) H0
    /\ counted (fun _ => False) (lay (fun _ => 0) segs)
    /\ (forall x, x < 100 \/ H0 <= x -> lay (fun _ => 0) segs x = 0)
    /\ (exists pg, start_pages wasm = Some pg /\ H0 <= pg * 65536).
Proof.
  intros wasm al H.
  destruct (start_ok_parts wasm al H) as (_ & ta & gl & H0 & segs & Ta & Hgl & Hg & Hs & HH & Hc & Hpg).
  exists ta, gl, H0, segs.
  split; [exact Ta |]. split; [exact Hgl |]. split; [exact Hg |]. split; [exact Hs |].
  split; [| split; [intros b [] | split; [exact (fun x Hx => segs_clear_out H0 segs x Hc Hx) | exact Hpg]]].
  apply heap_empty; [lia | lia |].
  intros c Hcl.
  rewrite (word_ext (lay (fun _ => 0) segs) (fun _ => 0) (hslot c)); [reflexivity |].
  intros x Hx. apply (segs_clear_out H0 segs x Hc). unfold hslot in Hx. lia.
Qed.

(* The routine that makes an empty table, run from the memory the module
   starts with and globals that hold the frontier global's initial value. *)
Theorem module_start_new_heap : forall wasm cs f al,
  start_ok wasm al = true -> In ((f, al), true) (mnews_heap wasm cs) ->
  exists gl H0 segs,
    module_global wasm gl = Some H0 /\ module_segs wasm = Some segs /\
    forall uo bo tbl Env Tgt path loc glo ev, clz_means uo -> glo gl = H0 ->
      1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
      al_over (mn_size (loc 0)) = false -> al_classed uo (al_sz (mn_size (loc 0))) = true ->
      (al_head uo (lay (fun _ => 0) segs) (al_sz (mn_size (loc 0))) = 0 ->
         al_wrap uo (glo gl) (al_sz (mn_size (loc 0))) = false
         /\ al_room uo (Env (ev :: path)) (lay (fun _ => 0) segs) (glo gl) (al_sz (mn_size (loc 0)))) ->
      exists c r tr s' Fu F',
        (forall fuel, (Fu <= fuel)%nat ->
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path f
                (mkC loc [] (lay (fun _ => 0) segs) glo ev) = Some (tr, ONext s'))
        /\ cstk s' = [r] /\ tab_inv 0 r (cmem s') /\ ms_cap (cmem s') r = u32 (loc 0)
        /\ 0 <= c < 13
        /\ heap_inv H0 (fun x => x = (u32 r, c)) F' (cmem s') (u32 (cglo s' gl))
        /\ counted (fun x => x = (u32 r, c)) (cmem s')
        /\ H0 <= u32 r.
Proof.
  intros wasm cs f al Hs Hn.
  destruct (module_heap_start wasm al Hs) as (ta & gl & H0 & segs & Ta & Hgl & Hg & Hsg & Inv & Hcn & _).
  destruct (module_mnew_heap wasm cs f al Hn) as (ta' & gl' & Ta' & Hgl' & New).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  exists gl, H0, segs. split; [exact Hg |]. split; [exact Hsg |].
  intros uo bo tbl Env Tgt path loc glo ev Hclz Eg Hcap Hsz Hov Hcl Hrm.
  pose proof Inv as (HB0 & _ & HM & _).
  assert (Up : u32 (glo gl) = H0) by (rewrite Eg; apply u32_id; lia).
  rewrite <- Up in Inv at 2.
  destruct (New uo bo tbl Env Tgt H0 (fun _ => False) (fun _ => []) path loc (lay (fun _ => 0) segs) glo ev
              Hclz Inv Hcap Hsz Hov Hcl Hrm)
    as (c & r & tr & s' & Fu & F' & HF & Sst & TInv & Ecap & Hc & _ & _ & Inv1 & _ & _ & Hcn1 & _).
  exists c, r, tr, s', Fu, F'.
  split; [exact HF |]. split; [exact Sst |]. split; [exact TInv |]. split; [exact Ecap |]. split; [exact Hc |].
  assert (Inv2 : heap_inv H0 (fun x => x = (u32 r, c)) F' (cmem s') (u32 (cglo s' gl))).
  { destruct Inv1 as (I1 & I2 & I3 & I4 & I5 & I6 & I7 & I8).
    split; [exact I1 |]. split; [exact I2 |]. split; [exact I3 |].
    split; [intros b [Hb | Hb]; [apply I4; left; left; exact Hb | apply I4; right; exact Hb] |].
    split; [intros b b' Hb Hb'; apply I5;
            [destruct Hb as [Hb | Hb]; [left; left; exact Hb | right; exact Hb]
            | destruct Hb' as [Hb' | Hb']; [left; left; exact Hb' | right; exact Hb']] |].
    split; [intros b Hb; apply I6; left; exact Hb |].
    split; [exact I7 |]. intros b Hb. apply I8. left. exact Hb. }
  split; [exact Inv2 |].
  split; [intros b Hb; apply (Hcn1 Hcn b); left; exact Hb |].
  destruct Inv2 as (_ & _ & _ & I4 & _).
  destruct (I4 (u32 r, c) (or_introl eq_refl)) as (_ & Bb & _). exact Bb.
Qed.

(* ══ FROM THE START, THROUGH THE PUTS ══════════════════════════════════ *)

Theorem module_start_puts_live : forall wasm csn fn al cs fs f dc ins cmp bal ra rb,
  start_ok wasm al = true -> In ((fn, al), true) (mnews_heap wasm csn) ->
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists gl H0 segs,
    module_global wasm gl = Some H0 /\ module_segs wasm = Some segs /\
    forall uo bo tbl Env Tgt path loc glo ev, clz_means uo -> glo gl = H0 ->
      1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
      al_over (mn_size (loc 0)) = false -> al_classed uo (al_sz (mn_size (loc 0))) = true ->
      (al_head uo (lay (fun _ => 0) segs) (al_sz (mn_size (loc 0))) = 0 ->
         al_wrap uo (glo gl) (al_sz (mn_size (loc 0))) = false
         /\ al_room uo (Env (ev :: path)) (lay (fun _ => 0) segs) (glo gl) (al_sz (mn_size (loc 0)))) ->
      exists r tr s' Fu,
        (forall fuel, (Fu <= fuel)%nat ->
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path fn
                (mkC loc [] (lay (fun _ => 0) segs) glo ev) = Some (tr, ONext s'))
        /\ cstk s' = [r]
        /\ forall n mem' glo' t',
             puts_from uo bo wasm tbl Env Tgt f gl (cmem s') (cglo s') r n mem' glo' t' ->
             exists L' F' ct', tab_live H0 L' F' mem' (u32 (glo' gl)) (Z.of_nat n) t' ct'.
Proof.
  intros wasm csn fn al cs fs f dc ins cmp bal ra rb Hs Hn H Hcm.
  destruct (module_heap_start wasm al Hs) as (ta & gl & H0 & segs & Ta & Hgl & Hg & Hsg & Inv & Hcn & _).
  destruct (module_mnew_heap wasm csn fn al Hn) as (ta' & gl' & Ta' & Hgl' & New).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (module_puts_live wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta2 & gl2 & Ta2 & Hgl2 & Puts).
  pose proof (one_frontier (module_trees wasm) al ta ta2 gl gl2 Ta Hgl Ta2 Hgl2) as <-.
  exists gl, H0, segs. split; [exact Hg |]. split; [exact Hsg |].
  intros uo bo tbl Env Tgt path loc glo ev Hclz Eg Hcap Hsz Hov Hcl Hrm.
  pose proof Inv as (HB0 & _ & HM & _).
  assert (Up : u32 (glo gl) = H0) by (rewrite Eg; apply u32_id; lia).
  rewrite <- Up in Inv at 2.
  destruct (New uo bo tbl Env Tgt H0 (fun _ => False) (fun _ => []) path loc (lay (fun _ => 0) segs) glo ev
              Hclz Inv Hcap Hsz Hov Hcl Hrm)
    as (c & r & tr & s' & Fu & F' & HF & Sst & TInv & Ecap & Hc & Hin & _ & Inv1 & _ & _ & Hcn1 & _).
  exists r, tr, s', Fu. split; [exact HF |]. split; [exact Sst |].
  intros n mem' glo' t' Hp.
  replace (Z.of_nat n) with (0 + Z.of_nat n) by lia.
  apply (Puts uo bo tbl Env Tgt Hclz _ _ _ n mem' glo' t' Hp H0 (fun x => x = (u32 r, c) \/ False) F' c 0).
  split; [exact Inv1 |]. split; [exact (Hcn1 Hcn) |]. split; [left; reflexivity |]. split; [exact TInv |].
  rewrite Ecap. exact Hin.
Qed.

Print Assumptions lay_out.
Print Assumptions starts_ok_sound.
Print Assumptions start_ok_no_start.
Print Assumptions ex_no_start.
Print Assumptions ex_has_start.
Print Assumptions module_heap_start.
Print Assumptions module_start_new_heap.
Print Assumptions module_start_puts_live.
