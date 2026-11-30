(* Almide trust spine — a path's statement shown false BY A RUN of the
   function's tree.

   GuardPathFalse.v shows a statement false in a state of GuardPath.v's
   machine: the path's own instructions, read off a window of bytes. That is
   the rule's side. The theorems the rule's acceptance stands on
   (GuardPathAdequate.v's `adequate`, `adequate_same`) are about the
   reference run of GuardWasmRef.v over the function's TREE; a refusal that
   stays on the machine speaks of another thing than the acceptance does.

   Here the refusal is put in the run's own terms. `escapes`: the tree gives
   a path from byte `a` to the access at byte `p`; `suf` is the tree's own
   list of instructions headed by the one at `a` (GuardWasmRef.v's `find`:
   the rest of the block that instruction stands in); and there is a run of
   `suf` (a state to start in, answers of the calls it makes) that comes to
   the access with its operands on the stack, in which the range read or
   written is NOT where the statement says: for `WLen h _`, not in the
   payload of the block local `h` points at, by the length word of ANY
   memory the run had; for `WFresh _`, not in the block of any call of the
   allocator the run made before the access.

   When `a` is the function's first instruction, `suf` is the whole tree and
   the run is a run of the function from its entry.

   `escapes_at`: the kernel makes that run itself and looks (a
   computation). `escapes_at_sound`: when it says `true`, there is such a
   run. `escapes_refutes`: then the statement is one the rule cannot have
   accepted for this path (`path_vc` fails): `adequate`, which says of an
   accepted statement that EVERY run of `suf` bears it out, read the other
   way round.

   What this does NOT say:
     - that the state the run starts in is one a run of the whole MODULE
       reaches, nor (when the path starts inside the function) one a run of
       the function reaches at `a`. It is a state written down: locals, a
       memory given as bytes, the answers of the calls. Whether it is a
       heap the language's runtime could have built is said in words beside
       each use, not proved.
     - that every false statement has such a run within the fuel given.
     - anything of a statement the tree gives no path for. *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardPathAdequate
  GuardWasmRefDiff.
Import ListNotations.
Open Scope Z_scope.

(* ── the range lies outside the block: `inside` denied, as a computation ── *)

Definition outsideb (len base lo n : Z) : bool :=
  (u32 base + PAYLOAD + len <=? M32)
  && negb (n =? 0)
  && negb ((u32 base + PAYLOAD <=? lo) && (lo + n <=? u32 base + PAYLOAD + len)).

Lemma outsideb_not_inside : forall len base lo n,
  outsideb len base lo n = true -> ~ inside len base lo n.
Proof.
  intros len base lo n H Hin. unfold outsideb in H.
  apply andb_prop in H. destruct H as [H H3].
  apply andb_prop in H. destruct H as [H1 H2].
  apply Z.leb_le in H1.
  apply negb_true_iff in H2. apply Z.eqb_neq in H2.
  apply negb_true_iff in H3.
  destruct (Hin H1) as [E | [Ha Hb]]; [contradiction |].
  apply Z.leb_le in Ha. apply Z.leb_le in Hb. rewrite Ha, Hb in H3. discriminate H3.
Qed.

Definition inb (q : nat) (l : list nat) : bool := existsb (Nat.eqb q) l.

Lemma inb_in : forall q l, In q l -> inb q l = true.
Proof.
  intros q l H. unfold inb. apply existsb_exists. exists q. split; [exact H | apply Nat.eqb_refl].
Qed.

(* One state of the trace does not bear the statement out: for `WLen`, the
   length word its memory holds puts the range outside; for `WFresh`, it is
   not a call of the allocator made before the access, or the block that
   call was asked for does not hold the range. *)
Definition escapes1 (O : orc) (alloc : Z) (ns : list node) (w : why) (x : cst) (lo n : Z)
                    (qy : nat * cst) : bool :=
  let y := snd qy in
  match w with
  | WLen h _ => outsideb (mload (cmem y) 40 (u32 (cloc x h) + 4)) (cloc x h) lo n
  | WFresh _ =>
      negb (inb (fst qy) (aposs alloc ns))
      || negb (cev y <? cev x)%nat
      || match cstk y with
         | sz :: _ => outsideb (u32 sz) (oval O (cev y) 0%nat) lo n
         | [] => true
         end
  end.

Definition escapesb (O : orc) (alloc : Z) (ns : list node) (w : why) (tr : trace) (x : cst)
                    (lo n : Z) : bool :=
  forallb (escapes1 O alloc ns w x lo n) tr.

Lemma escapesb_not_says : forall O alloc ns now w tr x lo n,
  escapesb O alloc ns w tr x lo n = true -> ~ says O alloc ns now w tr x lo n.
Proof.
  intros O alloc ns now w tr x lo n H Hs. unfold escapesb in H. rewrite forallb_forall in H.
  destruct w as [h v | k]; cbn [says] in Hs.
  - destruct Hs as (q & y & Hin & _ & Hi). specialize (H _ Hin). cbn [escapes1 snd] in H.
    exact (outsideb_not_inside _ _ _ _ H Hi).
  - destruct Hs as (q & y & sz & Hin & Ha & Hhd & Hi & Hlt). specialize (H _ Hin).
    cbn [escapes1 snd fst] in H.
    rewrite (inb_in _ _ Ha) in H.
    assert (E2 : (cev y <? cev x)%nat = true) by (apply Nat.ltb_lt; exact Hlt).
    rewrite E2 in H. cbn [negb orb] in H.
    destruct (cstk y) as [|sz' r]; [discriminate Hhd |].
    cbn [hd_error] in Hhd. injection Hhd as ->.
    exact (outsideb_not_inside _ _ _ _ H Hi).
Qed.

(* The list `find` gives is headed by the instruction at `a`: looked for
   again in that list, it is found at once. *)
Lemma find_self : forall fuel a ns suf,
  find fuel a ns = Some suf -> find 1 a suf = Some suf.
Proof.
  induction fuel as [|f IH]; intros a ns suf H; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  destruct (Nat.eqb (npos n) a) eqn:E.
  - injection H as <-. cbn [find]. rewrite E. reflexivity.
  - destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      cbv beta iota in H; try exact (IH a r suf H).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as <-. exact (IH a body s0 Eb).
      * exact (IH a r suf H).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as <-. exact (IH a body s0 Eb).
      * exact (IH a r suf H).
    + destruct (find f a thn) as [s0|] eqn:Et.
      * injection H as <-. exact (IH a thn s0 Et).
      * destruct (find f a els) as [s1|] eqn:Ee.
        -- injection H as <-. exact (IH a els s1 Ee).
        -- exact (IH a r suf H).
Qed.

(* ── the statement, and the computation that finds it ── *)

Section Escape.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition escapes (alloc : Z) (tree : list node) (a p : nat) (dst : bool) (w : why) : Prop :=
  exists suf ws fi,
    find (fuel_of tree) a tree = Some suf
    /\ has p suf = true
    /\ walk false alloc p (fuel_of tree) suf [] = WFound ws fi
    /\ exists fuel s tr o x lo n,
         run uo bo O fuel suf s = (tr, o)
         /\ In (p, x) tr
         /\ (needs fi <= length (cstk x))%nat
         /\ crange fi dst (cstk x) = Some (lo, n)
         /\ ~ says O alloc suf (now_mem ws) w tr x lo n.

(* A state of the trace at the access, with its operands, whose range no
   state of the trace bears out. *)
Definition escape_here (alloc : Z) (ns : list node) (p : nat) (fi : fin) (dst : bool) (w : why)
                       (tr : trace) (px : nat * cst) : bool :=
  Nat.eqb (fst px) p
  && (needs fi <=? length (cstk (snd px)))%nat
  && match crange fi dst (cstk (snd px)) with
     | Some (lo, n) => escapesb O alloc ns w tr (snd px) lo n
     | None => false
     end.

Definition escapes_at (alloc : Z) (tree : list node) (a p : nat) (dst : bool) (w : why)
                      (fuel : nat) (s : cst) : bool :=
  match find (fuel_of tree) a tree with
  | Some suf =>
      has p suf
      && match walk false alloc p (fuel_of tree) suf [] with
         | WFound _ fi =>
             let tr := fst (run uo bo O fuel suf s) in
             existsb (escape_here alloc suf p fi dst w tr) tr
         | _ => false
         end
  | None => false
  end.

Theorem escapes_at_sound : forall alloc tree a p dst w fuel s,
  escapes_at alloc tree a p dst w fuel s = true -> escapes alloc tree a p dst w.
Proof.
  intros alloc tree a p dst w fuel s H. unfold escapes_at in H.
  destruct (find (fuel_of tree) a tree) as [suf |] eqn:Ef; [| discriminate H].
  apply andb_prop in H. destruct H as [Eh H].
  destruct (walk false alloc p (fuel_of tree) suf []) as [ws fi | acc |] eqn:Ew; try discriminate H.
  destruct (run uo bo O fuel suf s) as [tr o] eqn:Er. cbn [fst] in H.
  apply existsb_exists in H. destruct H as ([q x] & Hin & Hh).
  unfold escape_here in Hh. cbn [fst snd] in Hh.
  apply andb_prop in Hh. destruct Hh as [Hh H3].
  apply andb_prop in Hh. destruct Hh as [H1 H2].
  apply Nat.eqb_eq in H1. subst q. apply Nat.leb_le in H2.
  destruct (crange fi dst (cstk x)) as [[lo n] |] eqn:Ec; [| discriminate H3].
  exists suf, ws, fi. refine (conj Ef (conj Eh (conj Ew _))).
  exists fuel, s, tr, o, x, lo, n.
  refine (conj Er (conj Hin (conj H2 (conj Ec _)))).
  exact (escapesb_not_says O alloc suf (now_mem ws) w tr x lo n H3).
Qed.

(* A statement with such a run is not one the rule accepted for this path:
   `adequate` says of an accepted statement that EVERY run of the list
   headed by the path's first instruction bears it out. *)
Theorem escapes_refutes : forall alloc a p tree bs rest dst w,
  incb (poss tree) = true ->
  same_reading alloc a p tree bs rest ->
  escapes alloc tree a p dst w ->
  ~ path_vc alloc bs rest dst w.
Proof.
  intros alloc a p tree bs rest dst w Hinc Hsame He Hvc.
  destruct He as (suf & ws & fi & Ef & Eh & Ew & fuel & s & tr & o & x & lo & n
                  & Hr & Hx & Hlen & Hc & Hn).
  destruct Hsame as (ws2 & fi2 & Ht2 & Hd2).
  unfold tree_reading in Ht2. rewrite Ef, Eh, Ew in Ht2. injection Ht2 as E1 E2. subst ws2 fi2.
  unfold path_vc in Hvc. rewrite Hd2 in Hvc.
  destruct (pplan ws fi dst w) as [pl|] eqn:Ep; [| contradiction].
  destruct (adequate uo bo O false alloc p fuel suf s tr o 1%nat a suf (fuel_of tree) ws fi dst w pl
              Hr (find_nodup _ _ _ _ Ef (incb_nodup _ Hinc)) (find_self _ _ _ _ Ef) Eh Ew Ep Hvc
              x Hx Hlen) as (lo' & n' & Hc' & Hs).
  rewrite Hc in Hc'. injection Hc' as E1 E2. subst lo' n'.
  exact (Hn Hs).
Qed.

End Escape.

Print Assumptions escapes_at_sound.
Print Assumptions escapes_refutes.

(* ── a state written down, and the answers of the calls ── *)

(* The locals by name (a name not given holds 0), the memory an image of
   bytes from address 0 (zero beyond it), every global 0, no call made. *)
Definition entry (locs : list (Z * Z)) (im : image) : cst :=
  mkC (rlook locs) [] (rbyte im) (fun _ => 0) 0%nat.

(* Every call leaves the memory the image, every global 0, and the number
   `r` as each of its results. With no store on the way to a call, that is
   a call that changes no byte; the allocator's answer is `r`. *)
Definition quiet (im : image) (r : Z) : orc :=
  mkO (fun _ => rbyte im) (fun _ _ => 0) (fun _ _ => r).

(* The numeric instructions mean what GuardWasmRefDiff.v's test against two
   engines takes them to mean. *)
Definition escapes_run (alloc : Z) (tree : list node) (a p : nat) (dst : bool) (w : why)
                       (fuel : nat) (locs : list (Z * Z)) (img : list Z) (r : Z) : bool :=
  let im := image_of img in
  escapes_at uo_real bo_real (quiet im r) alloc tree a p dst w fuel (entry locs im).

Theorem escapes_run_sound : forall alloc tree a p dst w fuel locs img r,
  escapes_run alloc tree a p dst w fuel locs img r = true ->
  escapes uo_real bo_real (quiet (image_of img) r) alloc tree a p dst w.
Proof.
  intros alloc tree a p dst w fuel locs img r H.
  exact (escapes_at_sound uo_real bo_real (quiet (image_of img) r) alloc tree a p dst w fuel
           (entry locs (image_of img)) H).
Qed.

(* ── examples ── *)

(* GuardPathAdequate.v's module (function 7 the allocator, one number in,
   one out), and the body that copies ONE BYTE MORE than it asked a block
   for:

     local.get 0 ; i32.load 4 ; local.tee 1 ; call 7 ; local.set 2
     local.get 2 ; i32.const 12 ; i32.add
     local.get 0 ; i32.const 12 ; i32.add
     local.get 1 ; i32.const 1 ; i32.add
     memory.copy                                   (byte 26)

   Started with local 0 = 16 in a memory whose every word is 8 (a block of
   8 bytes at 16) and the allocator answering 1000, the run copies 9 bytes
   to 1012: one past the 8 it asked for. *)
Definition ex_long : list Z :=
  [ 32; 0; 40; 2; 4; 34; 1; 16; 7; 33; 2;
    32; 2; 65; 12; 106; 32; 0; 65; 12; 106; 32; 1; 65; 1; 106;
    252; 10; 0; 0 ].

Definition ex_long_tree : list node := tree_or_nil ex_types [] ex_funcs (ex_long ++ [11]).

Definition ex_img : list Z := concat (repeat [8; 0; 0; 0] 64).

Example the_long_copy_escapes_in_a_run :
  escapes uo_real bo_real (quiet (image_of ex_img) 1000) 7 ex_long_tree 0 26 true (WFresh 0).
Proof. apply (escapes_run_sound 7 ex_long_tree 0 26 true (WFresh 0) 100 [(0, 16)]). vm_compute. reflexivity. Qed.

(* Controls. The body that copies what it asked for (GuardPathAdequate.v's
   `ex_tree2`) has no such run from the same state, nor from any: its
   statement is proved of every run. *)
Example the_exact_copy_does_not_escape_from_that_state :
  escapes_run 7 ex_tree2 0 23 true (WFresh 0) 100 [(0, 16)] ex_img 1000 = false.
Proof. vm_compute. reflexivity. Qed.

Example the_exact_copy_escapes_in_no_run : forall uo bo O,
  ~ escapes uo bo O 7 ex_tree2 0 23 true (WFresh 0).
Proof.
  intros uo bo O He.
  assert (Hinc : incb (poss ex_tree2) = true) by (vm_compute; reflexivity).
  exact (escapes_refutes uo bo O 7 0 23 ex_tree2 ex_window [] true (WFresh 0) Hinc
           the_two_readings_are_the_same He copy_into_fresh_block_written).
Qed.

(* A run that does not come to the access shows nothing: with no fuel the
   computation says `false`. *)
Example no_fuel_no_escape :
  escapes_run 7 ex_long_tree 0 26 true (WFresh 0) 0 [(0, 16)] ex_img 1000 = false.
Proof. vm_compute. reflexivity. Qed.

(* And the statement about the SOURCE of the long copy (9 bytes read from a
   payload of 8, `WLen 0 0`) escapes in the same run. *)
Example the_long_copy_reads_past_its_source :
  escapes uo_real bo_real (quiet (image_of ex_img) 1000) 7 ex_long_tree 0 26 false (WLen 0 0).
Proof. apply (escapes_run_sound 7 ex_long_tree 0 26 false (WLen 0 0) 100 [(0, 16)]). vm_compute. reflexivity. Qed.

(* A path that starts INSIDE the function. The same long copy after an
   instruction that never returns unless local 3 is zero:

     local.get 3 ; if ; unreachable ; end ; <the long copy>

   The path from the copy's first instruction (byte 6) to the copy (byte
   32) is a path of the tree, and the list headed by byte 6, run from the
   state above, escapes: nothing is said of how a run of the function
   comes to byte 6. *)
Definition ex_inner : list Z := [ 32; 3; 4; 64; 0; 11 ] ++ ex_long.

Definition ex_inner_tree : list node := tree_or_nil ex_types [] ex_funcs (ex_inner ++ [11]).

Example a_path_from_inside_the_function_escapes :
  escapes uo_real bo_real (quiet (image_of ex_img) 1000) 7 ex_inner_tree 6 32 true (WFresh 0).
Proof. apply (escapes_run_sound 7 ex_inner_tree 6 32 true (WFresh 0) 100 [(0, 16)]). vm_compute. reflexivity. Qed.
