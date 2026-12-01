(* Almide trust spine — where the allocator writes, of EVERY module's
   allocator at once.

   GuardAllocRun.v shows `alloc_writes` of one tree by one script, and says
   the script is to be run on each module's tree: a module's allocator
   differs from the body StructuralDecode.v lists in its three exits (the
   address of the out-of-memory message, which functions the exit calls and
   how many), in the number of the heap's global -- and so in the byte every
   later instruction starts at. Here the exits and the global are left open
   and the theorem is shown once:

     exit_of p q m x np nr rest
                         an exit: a constant, a call, and whatever follows.
     alloc_tree X1 X2 X3 gl
                         the allocator's tree, its three exits and the heap
                         global's number left open (with the body
                         StructuralDecode.v lists' own it is
                         GuardAllocRun.v's `alloc_probe_tree`:
                         `alloc_tree_probe`).
     alloc_tree_writes   `alloc_writes` of it, whatever the global's number
                         is and whatever the exits are, each a constant, a
                         call and anything after (GuardAllocRun.v's lemmas,
                         an instruction at a time: a run that comes to no
                         call never goes past an exit's second instruction).
     alloc_writes_repos  `alloc_writes` of a tree is `alloc_writes` of the
                         tree with its instructions' start bytes replaced
                         (GuardPartRepos.v).
     alloc_shape MT g    the kernel's check of a module's function `g`: the
                         exits and the global's number are read off `g`'s own
                         tree, and the tree is `alloc_tree` of them up to the
                         bytes its instructions start at.
     alloc_shape_at      a function the check answers `true` for has a tree
                         `alloc_writes` holds of.
     heap_parts MT al dc `alloc_shape` of `al`, and `dc`'s tree is the free
                         routine's (GuardFreeRun.v's `free_tree`).

   What it does NOT say: anything GuardAllocRun.v does not (a run that calls
   the exit, grows memory or takes the large list; that the block returned is
   free or large enough). That `g` IS the module's allocator is not said
   either: only that its body is the allocator's. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos.
Import ListNotations.
Open Scope Z_scope.

Definition exit_of (p q : nat) (m x : Z) (np nr : nat) (rest : list node) : list node :=
  NPlain p (QConst m) :: NCall q x np nr :: rest.

Definition alloc_tree (X1 X2 X3 : list node) (gl : Z) : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QConst 15); NPlain 4 (QBin 106); NPlain 5 (QConst 4294967292); NPlain 7
   (QBin 113); NPlain 8 (QSet 3); NPlain 10 (QGet 3); NPlain 12 (QGet 0); NPlain 14 (QBin 73); NIf 15
   false false X1 []; NPlain 27 (QGet 3); NPlain 29 (QConst 16); NPlain 31 (QBin 73); NIf 32 false false
   [NPlain 34 (QConst 16); NPlain 36 (QSet 3)] []; NPlain 39 (QConst 28); NPlain 41 (QGet 3); NPlain 43
   (QConst 1); NPlain 45 (QBin 107); NPlain 46 (QUn 103); NPlain 47 (QBin 107); NPlain 48 (QSet 2);
   NPlain 50 (QGet 2); NPlain 52 (QConst 13); NPlain 54 (QBin 73); NIf 55 false true [NPlain 57 (QGet
   2); NPlain 59 (QConst 2); NPlain 61 (QBin 116); NPlain 62 (QConst 48); NPlain 64 (QBin 106); NPlain
   65 (QSet 2); NPlain 67 (QGet 2); NPlain 69 (QLoad 40 0); NPlain 72 (QTee 4); NIf 74 false false
   [NPlain 76 (QGet 2); NPlain 78 (QGet 4); NPlain 80 (QLoad 40 12); NPlain 83 (QStore 54 0); NPlain 86
   (QGet 4); NPlain 88 (QConst 1); NPlain 90 (QStore 54 0); NPlain 93 (QGet 4); NPlain 95 (QGet 0);
   NPlain 97 (QStore 54 4); NPlain 100 (QGet 4); NPlain 102 (QConst 16); NPlain 104 (QGet 2); NPlain 106
   (QConst 48); NPlain 108 (QBin 107); NPlain 109 (QConst 2); NPlain 111 (QBin 118); NPlain 112 (QBin
   116); NPlain 113 (QConst 12); NPlain 115 (QBin 107); NPlain 116 (QStore 54 8); NPlain 119 (QGet 4);
   NReturn 121] []; NPlain 123 (QConst 28); NPlain 125 (QGet 3); NPlain 127 (QConst 1); NPlain 129 (QBin
   107); NPlain 130 (QUn 103); NPlain 131 (QBin 107); NPlain 132 (QSet 2); NPlain 134 (QConst 16);
   NPlain 136 (QGet 2); NPlain 138 (QBin 116); NPlain 139 (QSet 3)] [NPlain 142 (QConst 0); NPlain 144
   (QLoad 40 12); NPlain 147 (QSet 7); NBlock 149 false [NLoop 151 false [NPlain 153 (QGet 7); NPlain
   155 (QConst 0); NPlain 157 (QBin 71); NPlain 158 (QGet 7); NPlain 160 (QLoad 40 4); NPlain 163 (QGet
   3); NPlain 165 (QBin 73); NPlain 166 (QBin 113); NPlain 167 (QUn 69); NBrIf 168 1; NPlain 170 (QGet
   6); NPlain 172 (QSet 5); NPlain 174 (QGet 7); NPlain 176 (QSet 6); NPlain 178 (QGet 7); NPlain 180
   (QLoad 40 12); NPlain 183 (QSet 7); NBr 185 0]]; NPlain 189 (QGet 7); NPlain 191 (QConst 0); NPlain
   193 (QBin 71); NIf 194 false false [NPlain 196 (QGet 7); NPlain 198 (QLoad 40 4); NPlain 201 (QSet
   8); NPlain 203 (QGet 8); NPlain 205 (QGet 3); NPlain 207 (QBin 107); NPlain 208 (QConst 65536);
   NPlain 212 (QBin 79); NIf 213 false true [NPlain 215 (QGet 7); NPlain 217 (QGet 3); NPlain 219 (QBin
   106); NPlain 220 (QSet 9); NPlain 222 (QGet 9); NPlain 224 (QConst 0); NPlain 226 (QStore 54 0);
   NPlain 229 (QGet 9); NPlain 231 (QGet 8); NPlain 233 (QGet 3); NPlain 235 (QBin 107); NPlain 236
   (QStore 54 4); NPlain 239 (QGet 9); NPlain 241 (QGet 7); NPlain 243 (QLoad 40 12); NPlain 246 (QStore
   54 12); NPlain 249 (QGet 6); NPlain 251 (QGet 9); NPlain 253 (QStore 54 12); NPlain 256 (QGet 3);
   NPlain 258 (QSet 8)] [NPlain 261 (QGet 6); NPlain 263 (QGet 7); NPlain 265 (QLoad 40 12); NPlain 268
   (QStore 54 12)]; NPlain 272 (QGet 7); NPlain 274 (QConst 1); NPlain 276 (QStore 54 0); NPlain 279
   (QGet 7); NPlain 281 (QGet 0); NPlain 283 (QStore 54 4); NPlain 286 (QGet 7); NPlain 288 (QGet 8);
   NPlain 290 (QConst 12); NPlain 292 (QBin 107); NPlain 293 (QStore 54 8); NPlain 296 (QGet 7); NReturn
   298] []; NPlain 300 (QGet 6); NPlain 302 (QGet 6); NPlain 304 (QLoad 40 4); NPlain 307 (QBin 106);
   NPlain 308 (QGGet gl); NPlain 310 (QBin 70); NIf 311 false false [NPlain 313 (QGet 5); NPlain 315
   (QConst 0); NPlain 317 (QStore 54 12); NPlain 320 (QGet 6); NPlain 322 (QGSet gl)] []]; NPlain 326
   (QGGet gl); NPlain 328 (QSet 1); NPlain 330 (QGet 1); NPlain 332 (QConst 12); NPlain 334 (QBin 106);
   NPlain 335 (QGet 0); NPlain 337 (QBin 106); NPlain 338 (QConst 3); NPlain 340 (QBin 106); NPlain 341
   (QConst 4294967292); NPlain 343 (QBin 113); NPlain 344 (QSet 2); NPlain 346 (QGet 3); NPlain 348
   (QConst 65536); NPlain 352 (QBin 77); NIf 353 false false [NPlain 355 (QGet 1); NPlain 357 (QGet 3);
   NPlain 359 (QBin 106); NPlain 360 (QSet 2)] []; NPlain 363 (QGet 2); NPlain 365 (QGet 1); NPlain 367
   (QBin 73); NIf 368 false false X2 []; NPlain 380 (QGet 2); NOther 382 0 1 false; NPlain 384 (QConst
   16); NPlain 386 (QBin 116); NPlain 387 (QBin 75); NIf 388 false false [NPlain 390 (QGet 2); NOther
   392 0 1 false; NPlain 394 (QConst 16); NPlain 396 (QBin 116); NPlain 397 (QBin 107); NPlain 398
   (QConst 65535); NPlain 402 (QBin 106); NPlain 403 (QConst 16); NPlain 405 (QBin 118); NOther 406 0 1
   false; NPlain 408 (QGet 2); NOther 410 0 1 false; NPlain 412 (QConst 16); NPlain 414 (QBin 116);
   NPlain 415 (QBin 107); NPlain 416 (QConst 65535); NPlain 420 (QBin 106); NPlain 421 (QConst 16);
   NPlain 423 (QBin 118); NOther 424 0 1 false; NPlain 426 (QBin 75); NPlain 427 QSelect; NOther 428 1 1
   true; NPlain 430 (QConst 0); NPlain 432 (QBin 72); NIf 433 false false X3 []] []; NPlain 446 (QGet
   1); NPlain 448 (QConst 1); NPlain 450 (QStore 54 0); NPlain 453 (QGet 1); NPlain 455 (QGet 0); NPlain
   457 (QStore 54 4); NPlain 460 (QGet 1); NPlain 462 (QGet 3); NPlain 464 (QConst 12); NPlain 466 (QBin
   107); NPlain 467 (QStore 54 8); NPlain 470 (QGet 2); NPlain 472 (QGSet gl); NPlain 474 (QGet 1)].

Lemma alloc_tree_probe :
  alloc_tree (exit_of 17 19 0 6 1 0 [NPlain 21 (QConst 1); NCall 23 2 1 0; NUnreachable 25])
             (exit_of 370 372 0 6 1 0 [NPlain 374 (QConst 1); NCall 376 2 1 0; NUnreachable 378])
             (exit_of 435 437 0 6 1 0 [NPlain 439 (QConst 1); NCall 441 2 1 0; NUnreachable 443]) 1
  = alloc_probe_tree.
Proof. reflexivity. Qed.

(* A byte among a tree's wild ones: past a part of the list that is not
   written out (what follows an exit's call). *)
Ltac in_wild := repeat first [left; reflexivity | right | (apply in_or_app; right)].

(* GuardAllocRun.v's `kq_step`, the wild bytes shown beforehand (the exits'
   are variables). *)
Ltac kx_step :=
  lazymatch goal with
  | |- KQ _ _ _ _ _ (NPlain _ _ :: _) _ _ _ _ =>
      eapply KQ_plain;
      [ cbn -[mload mstore bsem usem u32]; unfold with_stk; cbn [cloc cstk cmem cglo cev]; reflexivity
      | intros ? ]
  | |- KQ _ _ _ _ _ (NOther _ _ _ false :: _) _ _ _ _ =>
      eapply KQ_other; [cbn [results map seq app skipn]; reflexivity | intros ? ]
  | |- KQ _ _ _ _ _ (NCall _ _ _ _ :: _) _ _ _ _ =>
      apply KQ_wild; cbn [npos]; assumption
  | |- KQ _ _ _ _ _ (NOther _ _ _ true :: _) _ _ _ _ =>
      apply KQ_wild; cbn [npos]; assumption
  | |- KQ _ _ _ _ _ (NBlock _ _ (NLoop _ _ _ :: _) :: _) _ _ _ _ =>
      apply KQ_block_wild; cbn [npos]; assumption
  | |- KQ _ _ _ _ _ (NIf _ false _ _ _ :: _) _ _ _ _ =>
      let Ec := fresh "Ec" in apply KQ_if; intros Ec ?
  | |- KQ _ _ _ _ _ [] _ (goes_on _ _ _ _ _ _ _ _ _) _ _ =>
      apply KQ_on; intros ?
  end.

Theorem alloc_tree_writes : forall p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl,
  alloc_writes (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                           (exit_of p3 q3 m3 x3 np3 nr3 r3) gl).
Proof.
  intros p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl.
  apply alloc_writes_intro. intros uo bo O fuel s.
  destruct s as [l0 st0 m0 g0 e0]. cbn [cmem].
  remember (wild (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                             (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)) as W eqn:EW.
  assert (Hq1 : In q1 W) by (rewrite EW; unfold alloc_tree, exit_of, wild; cbn [flat_map wild1 app]; in_wild).
  assert (Hq2 : In q2 W) by (rewrite EW; unfold alloc_tree, exit_of, wild; cbn [flat_map wild1 app]; in_wild).
  assert (Hq3 : In q3 W) by (rewrite EW; unfold alloc_tree, exit_of, wild; cbn [flat_map wild1 app]; in_wild).
  assert (Hlp : In 151%nat W) by (rewrite EW; unfold alloc_tree, exit_of, wild; cbn [flat_map wild1 app]; in_wild).
  assert (Hgr : In 428%nat W) by (rewrite EW; unfold alloc_tree, exit_of, wild; cbn [flat_map wild1 app]; in_wild).
  clear EW.
  unfold alloc_tree, exit_of.
  repeat kx_step.
  all: first [apply KQ_ret | apply KQ_nil]; kq_end.
Qed.

Print Assumptions alloc_tree_writes.

(* ── the start bytes replaced ── *)

Lemma wild_repos_all : forall rho b,
  Forall (fun n => wild1 (repos1 rho n) = map rho (wild1 n)) b ->
  flat_map wild1 (map (repos1 rho) b) = map rho (flat_map wild1 b).
Proof.
  intros rho b H. induction H as [|n r Hn _ IH]; [reflexivity |].
  cbn [map flat_map]. rewrite Hn, IH, map_app. reflexivity.
Qed.

Lemma wild1_repos : forall rho n, wild1 (repos1 rho n) = map rho (wild1 n).
Proof.
  intros rho. apply each_node.
  - intros p res body H. cbn [repos1 wild1]. exact (wild_repos_all rho body H).
  - intros p res body H. cbn [repos1 wild1 map]. f_equal. exact (wild_repos_all rho body H).
  - intros p res he thn els Ht He. cbn [repos1 wild1].
    rewrite map_app, (wild_repos_all rho thn Ht), (wild_repos_all rho els He). reflexivity.
  - intros n. destruct n; try exact I; try reflexivity.
    match goal with b : bool |- _ => destruct b end; reflexivity.
Qed.

Theorem wild_repos : forall rho ns, wild (repos rho ns) = map rho (wild ns).
Proof.
  intros rho ns. unfold wild, repos. apply wild_repos_all. apply Forall_forall. intros n _.
  exact (wild1_repos rho n).
Qed.

Theorem alloc_writes_repos : forall rho t, alloc_writes t -> alloc_writes (repos rho t).
Proof.
  intros rho t H uo bo O fuel s tr o Hrun Htame sf Hsf.
  rewrite run_repos in Hrun. destruct (run uo bo O fuel t s) as [tr0 o0] eqn:E.
  injection Hrun as <- <-.
  apply (H uo bo O fuel s tr0 o0 E); [| exact Hsf].
  intros q y Hin Hw. apply (Htame (rho q) y).
  - apply in_map_iff. exists (q, y). split; [reflexivity | exact Hin].
  - rewrite wild_repos. apply in_map. exact Hw.
Qed.

Print Assumptions alloc_writes_repos.

(* ══ THE KERNEL'S CHECK ════════════════════════════════════════════════ *)

(* An exit read off a tree, its start bytes moved out of the way of the
   bytes `alloc_tree`'s own instructions are written with (a thousand up:
   those are below 477). *)
Definition up (p : nat) : nat := (p + 1000)%nat.

Definition exit_up (X : list node) : option (list node) :=
  match X with
  | NPlain p (QConst m) :: NCall q x np nr :: rest => Some (exit_of (up p) (up q) m x np nr (repos up rest))
  | _ => None
  end.

Lemma exit_up_is : forall X Y,
  exit_up X = Some Y -> exists p q m x np nr rest, Y = exit_of p q m x np nr rest.
Proof.
  intros X Y H. unfold exit_up in H.
  repeat match type of H with
         | match ?v with _ => _ end = Some _ => destruct v; try discriminate H
         end.
  injection H as <-. do 7 eexists. reflexivity.
Qed.

Definition then_of (n : option node) : option (list node) :=
  match n with
  | Some (NIf _ _ _ thn _) => Some thn
  | _ => None
  end.

(* The number of the first global the tree's own list reads. *)
Fixpoint first_gget (t : list node) : option Z :=
  match t with
  | [] => None
  | NPlain _ (QGGet g) :: _ => Some g
  | _ :: r => first_gget r
  end.

(* `alloc_tree` of what is read off a tree: the first exit is the tenth
   instruction's, the second the forty-fifth's, the third the last
   instruction's of the fifty-first's. *)
Definition alloc_base (t : list node) : option (list node) :=
  match then_of (nth_error t 9), then_of (nth_error t 44), then_of (nth_error t 50), first_gget t with
  | Some X1, Some X2, Some B, Some gl =>
      match exit_up X1, exit_up X2, then_of (nth_error B 25) with
      | Some Y1, Some Y2, Some X3 =>
          match exit_up X3 with
          | Some Y3 => Some (alloc_tree Y1 Y2 Y3 gl)
          | None => None
          end
      | _, _, _ => None
      end
  | _, _, _, _ => None
  end.

Lemma alloc_base_writes : forall t T0, alloc_base t = Some T0 -> alloc_writes T0.
Proof.
  intros t T0 H. unfold alloc_base in H.
  destruct (then_of (nth_error t 9)) as [X1|]; [| discriminate H].
  destruct (then_of (nth_error t 44)) as [X2|]; [| discriminate H].
  destruct (then_of (nth_error t 50)) as [B|]; [| discriminate H].
  destruct (first_gget t) as [gl|]; [| discriminate H].
  destruct (exit_up X1) as [Y1|] eqn:E1; [| discriminate H].
  destruct (exit_up X2) as [Y2|] eqn:E2; [| discriminate H].
  destruct (then_of (nth_error B 25)) as [X3|]; [| discriminate H].
  destruct (exit_up X3) as [Y3|] eqn:E3; [| discriminate H].
  injection H as <-.
  destruct (exit_up_is X1 Y1 E1) as (p1 & q1 & m1 & x1 & np1 & nr1 & r1 & ->).
  destruct (exit_up_is X2 Y2 E2) as (p2 & q2 & m2 & x2 & np2 & nr2 & r2 & ->).
  destruct (exit_up_is X3 Y3 E3) as (p3 & q3 & m3 & x3 & np3 & nr3 & r3 & ->).
  apply alloc_tree_writes.
Qed.

Definition alloc_shape (MT : list (Z * list node)) (g : Z) : bool :=
  match tab MT g with
  | Some t =>
      match alloc_base t with
      | Some T0 => same_upto MT T0 g
      | None => false
      end
  | None => false
  end.

Theorem alloc_shape_at : forall wasm g,
  alloc_shape (module_trees wasm) g = true ->
  0 <= g /\ exists ta, tab (module_trees wasm) g = Some ta /\ alloc_writes ta.
Proof.
  intros wasm g H. unfold alloc_shape in H.
  destruct (tab (module_trees wasm) g) as [t|] eqn:Et; [| discriminate H].
  destruct (alloc_base t) as [T0|] eqn:Eb; [| discriminate H].
  destruct (same_upto_at wasm _ g H) as (H0 & rho & Er).
  rewrite Et in Er.
  split; [exact H0 |]. exists (repos rho T0). split; [exact Er |].
  apply alloc_writes_repos. exact (alloc_base_writes t T0 Eb).
Qed.

Definition heap_parts (MT : list (Z * list node)) (al dc : Z) : bool :=
  alloc_shape MT al
  && ((0 <=? dc) && match tab MT dc with Some t => tree_eqb t free_tree | None => false end).

Theorem heap_parts_at : forall wasm al dc,
  heap_parts (module_trees wasm) al dc = true ->
  0 <= al /\ 0 <= dc /\ tab (module_trees wasm) dc = Some free_tree
  /\ exists ta, tab (module_trees wasm) al = Some ta /\ alloc_writes ta.
Proof.
  intros wasm al dc H. unfold heap_parts in H. apply andb_true_iff in H. destruct H as [Ha Hd].
  destruct (alloc_shape_at wasm al Ha) as (A0 & ta & Ta & Aw).
  destruct (tab_at wasm dc free_tree Hd) as [D0 Td].
  split; [exact A0 |]. split; [exact D0 |]. split; [exact Td |]. exists ta. split; [exact Ta | exact Aw].
Qed.

Print Assumptions alloc_shape_at.
Print Assumptions heap_parts_at.
