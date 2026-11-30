(* Almide trust spine — where a value on the stack came from, followed over
   the joins of a function's tree and through the functions it calls.

   The rules that read a path (GuardPath.v, GuardHeaderFreshTree.v) say of
   an address "what an allocation of the path returned". A path stops at a
   join: a local assigned in both arms of an `if`, or in a loop, is to them
   a value nobody knows. And a call of another function leaves them a value
   nobody knows, whatever that function hands back.

   Here a value is followed as ONE OF SEVERAL sources:

     `SParam i`   what local `i` held when the function was entered
     `SFresh`     what a call of the allocator left, in this function's run
                  or in the run of a function it called, as deep as the
                  execution goes
     `SSized n`   the same, of a call of the allocator that had `n` on top
                  of the stack it was called on (the allocator takes one
                  operand: the size asked for). A call of the allocator
                  leaves this when the description has the constant `n` on
                  top of the stack, and `SFresh` otherwise.
     `SConst c`   the constant `c` (an `i32.const` or an `i64.const`): the
                  size above, or an address in the static area.

   `an1` / `seqa an1` run a tree on a description of the state: per local
   and per stack slot, a list of sources the value is one of, or nothing
   known. An `if` and a block join the descriptions that reach their end; a
   loop is run on a description of its locals that the checker finds by
   running the body a bounded number of times and then CHECKS (the entry
   and every branch back are within it), so nothing about a loop is taken
   from outside. A call of a function `sm` gives a summary to (`a list of
   sources each result is one of`, in the callee's own parameters) leaves
   the join of what the summary names: `SFresh`, or what the caller passed.

     `frame_prov`   in every run of the tree from a state the entry
                    description holds of, given that each call of a
                    summarised function answered within its summary
                    (`calls_ok`): every time the run stands at an
                    instruction, a description `note` accepted there holds
                    of the state (`noted`), and the value the run ends on is
                    one of the sources the exits' descriptions name
                    (`exit_ok`).

     `prov_exec`    in an execution through the calls (GuardCalleeExec.v's
                    `exec_r`), with every summary checked on its own
                    function's tree (`Hsm`), `calls_ok` is no premise any
                    more: the same two conclusions, `SFresh` read as
                    `alloc_in`.

     `prov_frame_exec`   the same on the bodies of a module: `sums_ok` is a
                    computation the kernel runs on the listed bodies, and
                    `prov_ok` one it runs on the function's; then at every
                    listed load or store, the address is one of the named
                    sources, and the access reaches no further past it than
                    EACH of them allows (`reach_of`): twelve bytes past what
                    a local held at entry or a call of the allocator left;
                    twelve and `n` bytes past what a call of the allocator
                    with `n` on top of its stack left, for `n` below 2^31
                    (`reach_sized`); and, past a constant, as far as `hp`
                    when the constant is 100 or more (the number the
                    statement is given as the heap's start: the bytes
                    touched then end at or below it), or as far as 48 when
                    it is 16 to 48: never a byte of the free lists' table,
                    which is the thirteen words from 48, and never one of
                    the sixteen bytes from 0, where the allocator's list of
                    large blocks keeps its sentinel (`reach_const`).

     `frame_prov_upto` / `prov_upto` / `prov_frame_upto`   the same of a run
                    that has COME TO a state `x`: only the calls the run met
                    before `x`, answered by then, are asked about (each by an
                    execution of the callee that ended: `exec_r_upto`), and
                    nothing is asked of the call the run may stand at in `x`
                    or of any later one. A machine that stops inside a call
                    (a trap, an exit) has come to every state before it, so
                    the accesses before a call that never returns are spoken
                    of. `SFresh` and `SSized n` are then read as
                    `alloc_before`: what a call of the allocator left BEFORE
                    the run came to `x` (the call was answered by then; or it
                    is in the run of a function called and returned by then).
                    `alloc_before_in`: of a whole execution this says no less
                    than `prov_exec`.

   `propose`, `collect` and `note_col` compute what to state (summaries, the
   accesses to list). Nothing is proved of them and nothing rests on them:
   what they return is checked by `sums_ok` and `prov_ok`.

   What it does NOT say. Position only: that the allocator hands out a
   block, that a block it was asked `n` bytes for has twelve and `n` bytes
   (the numbers 12 and `12 + n` are `reach_of`'s, a definition of this file:
   the allocator's own body is not read here), and that the block is still
   live at the access (a release is not looked for: not by a call in between,
   and not by the function itself, so an access just after the function's own
   release of the block, or through an address a growing routine has moved
   away from, is listed all the same). In the theorems about a WHOLE
   execution (`prov_exec`, `prov_frame_exec`) the allocator's call is found
   somewhere in the execution (`alloc_in`), and of an execution that reaches a
   call which does not return they say nothing (`exec_r` asks every call for
   its end state; a trap has none): the forms "up to a state" above are the
   ones that say the call came before the access, and that speak of the
   accesses before a call that never returns. What those still ask: that the
   calls ANSWERED before the state were answered by executions of the callees
   that ended (so of a callee's own run that stops, it is the callee's
   instance of the theorem that speaks, not the caller's). A
   parameter's entry value is whatever the caller passed. An access listed
   under two sizes is within the smaller. That `hp` is the heap's start is
   not said here (GuardFunction.v's `module_heap` says it of a module, and a
   statement that wants it carries that lemma beside this one), nor that
   nothing but static data lies below it. `exec_r` is GuardCalleeExec.v's
   own account of a call; the reference run is this development's own
   definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHAT IS KNOWN OF A VALUE ══════════════════════════════════════════ *)

Inductive src : Type :=
  | SFresh
  | SParam (i : nat)
  | SConst (c : Z)
  | SSized (n : Z).

Definition src_eqb (a b : src) : bool :=
  match a, b with
  | SFresh, SFresh => true
  | SParam i, SParam j => Nat.eqb i j
  | SConst c, SConst d => c =? d
  | SSized n, SSized m => n =? m
  | _, _ => false
  end.

Lemma src_eqb_eq : forall a b, src_eqb a b = true -> a = b.
Proof.
  intros [|i|c|n] [|j|d|m] H; cbn in H; try discriminate H.
  - reflexivity.
  - apply Nat.eqb_eq in H. subst j. reflexivity.
  - apply Z.eqb_eq in H. subst d. reflexivity.
  - apply Z.eqb_eq in H. subst m. reflexivity.
Qed.

Lemma src_eqb_refl : forall a, src_eqb a a = true.
Proof. intros [|i|c|n]; cbn; [reflexivity | apply Nat.eqb_refl | apply Z.eqb_refl | apply Z.eqb_refl]. Qed.

(* `None`: nothing known. `Some l`: one of `l`. *)
Definition aval : Type := option (list src).

Definition mem_src (r : src) (l : list src) : bool := existsb (src_eqb r) l.

Lemma mem_src_in : forall r l, mem_src r l = true -> In r l.
Proof.
  intros r l H. unfold mem_src in H. apply existsb_exists in H. destruct H as (x & Hx & He).
  apply src_eqb_eq in He. subst x. exact Hx.
Qed.

Lemma in_mem_src : forall r l, In r l -> mem_src r l = true.
Proof.
  intros r l H. unfold mem_src. apply existsb_exists. exists r. split; [exact H | apply src_eqb_refl].
Qed.

Definition ale (a b : aval) : bool :=
  match b with
  | None => true
  | Some lb =>
      match a with
      | None => false
      | Some la => forallb (fun r => mem_src r lb) la
      end
  end.

Definition ajoin (a b : aval) : aval :=
  match a, b with
  | Some la, Some lb => Some (la ++ filter (fun r => negb (mem_src r la)) lb)
  | _, _ => None
  end.

Lemma ale_refl : forall a, ale a a = true.
Proof.
  intros [la|]; [| reflexivity]. cbn [ale]. apply forallb_forall. intros r Hr. exact (in_mem_src r la Hr).
Qed.

(* Position by position; past the shorter list nothing is known. *)
Fixpoint zipj (l1 l2 : list aval) : list aval :=
  match l1, l2 with
  | a :: r1, b :: r2 => ajoin a b :: zipj r1 r2
  | _, _ => []
  end.

(* `l1` is within `l2`: a position `l2` does not have is one nothing is
   known of. *)
Fixpoint lle (l1 l2 : list aval) {struct l2} : bool :=
  match l2 with
  | [] => true
  | b :: r2 =>
      match l1 with
      | [] => ale None b && lle [] r2
      | a :: r1 => ale a b && lle r1 r2
      end
  end.

Lemma lle_nth : forall l2 l1, lle l1 l2 = true -> forall n, ale (nth n l1 None) (nth n l2 None) = true.
Proof.
  induction l2 as [|b r2 IH]; intros l1 H n.
  - destruct n; reflexivity.
  - cbn [lle] in H. destruct l1 as [|a r1].
    + apply andb_prop in H. destruct H as [Hb Hr]. destruct n as [|n]; cbn [nth].
      * exact Hb.
      * specialize (IH [] Hr n). destruct n; exact IH.
    + apply andb_prop in H. destruct H as [Hb Hr]. destruct n as [|n]; cbn [nth].
      * exact Hb.
      * exact (IH r1 Hr n).
Qed.

Lemma lle_refl : forall l, lle l l = true.
Proof.
  induction l as [|a r IH]; [reflexivity |]. cbn [lle]. rewrite ale_refl, IH. reflexivity.
Qed.

(* A local written: the list grows to reach it. *)
Fixpoint upd (n : nat) (v : aval) (l : list aval) : list aval :=
  match n, l with
  | O, [] => [v]
  | O, _ :: r => v :: r
  | S n', [] => None :: upd n' v []
  | S n', a :: r => a :: upd n' v r
  end.

Lemma nth_upd : forall n v l m, nth m (upd n v l) None = if Nat.eqb m n then v else nth m l None.
Proof.
  induction n as [|n IH]; intros v l m.
  - destruct l as [|a r]; destruct m as [|m]; cbn [upd nth Nat.eqb]; try reflexivity.
    destruct m; reflexivity.
  - destruct l as [|a r]; destruct m as [|m]; cbn [upd nth Nat.eqb]; try reflexivity.
    + rewrite IH. destruct (Nat.eqb m n); [reflexivity | destruct m; reflexivity].
    + apply IH.
Qed.

Definition alook (ls : list aval) (x : Z) : aval :=
  if x <? 0 then None else nth (Z.to_nat x) ls None.

Definition aset (ls : list aval) (x : Z) (v : aval) : list aval :=
  if x <? 0 then ls else upd (Z.to_nat x) v ls.

(* The locals and the stack of the block now running. *)
Record ast : Type := mkA { alocs : list aval; astk : list aval }.

Definition aplain (i : plain) (a : ast) : option ast :=
  let ls := alocs a in
  let st := astk a in
  match i with
  | QNop => Some a
  | QGet x => Some (mkA ls (alook ls x :: st))
  | QSet x => match st with v :: r => Some (mkA (aset ls x v) r) | [] => None end
  | QTee x => match st with v :: r => Some (mkA (aset ls x v) (v :: r)) | [] => None end
  | QGGet _ => Some (mkA ls (None :: st))
  | QConst c => Some (mkA ls (Some [SConst c] :: st))
  | QFConst _ => Some (mkA ls (None :: st))
  | QGSet _ => match st with _ :: r => Some (mkA ls r) | [] => None end
  | QDrop => match st with _ :: r => Some (mkA ls r) | [] => None end
  | QUn _ => match st with _ :: r => Some (mkA ls (None :: r)) | [] => None end
  | QLoad _ _ => match st with _ :: r => Some (mkA ls (None :: r)) | [] => None end
  | QBin _ => match st with _ :: _ :: r => Some (mkA ls (None :: r)) | _ => None end
  | QStore _ _ => match st with _ :: _ :: r => Some (mkA ls r) | _ => None end
  | QSelect => match st with _ :: b :: a0 :: r => Some (mkA ls (ajoin a0 b :: r)) | _ => None end
  | QCopy => match st with _ :: _ :: _ :: r => Some (mkA ls r) | _ => None end
  | QFill => match st with _ :: _ :: _ :: r => Some (mkA ls r) | _ => None end
  end.

Definition top_of (e : ast) : aval := match astk e with v :: _ => v | [] => None end.

(* Leaving a block entered on `outer`. *)
Definition aleave (res : bool) (outer : list aval) (e : ast) : ast :=
  mkA (alocs e) (if res then top_of e :: outer else outer).

Definition sjoin (a b : ast) : ast := mkA (zipj (alocs a) (alocs b)) (zipj (astk a) (astk b)).

Fixpoint sjoins (l : list ast) : option ast :=
  match l with
  | [] => None
  | e :: r => match sjoins r with None => Some e | Some j => Some (sjoin e j) end
  end.

(* What a list of instructions leaves: the description at its end (none:
   the end is not reached), at each branch out with how many blocks more it
   leaves, at each `return`; and what `note` gave along the way. *)
Definition fact : Type := (nat * nat * aval)%type.
Definition ares : Type := (option ast * list (nat * ast) * list ast * list fact)%type.

Definition here (brs : list (nat * ast)) : list ast :=
  map snd (filter (fun b : nat * ast => Nat.eqb (fst b) 0) brs).

Definition outer_brs (brs : list (nat * ast)) : list (nat * ast) :=
  map (fun b : nat * ast => (pred (fst b), snd b))
      (filter (fun b : nat * ast => negb (Nat.eqb (fst b) 0)) brs).

Definition opt (o : option ast) : list ast := match o with Some e => [e] | None => [] end.

Lemma here_in : forall brs e, In (0%nat, e) brs -> In e (here brs).
Proof.
  intros brs e H. unfold here. apply in_map_iff. exists (0%nat, e). split; [reflexivity |].
  apply filter_In. split; [exact H | reflexivity].
Qed.

Lemma outer_in : forall brs l e, In (S l, e) brs -> In (l, e) (outer_brs brs).
Proof.
  intros brs l e H. unfold outer_brs. apply in_map_iff. exists (S l, e). split; [reflexivity |].
  apply filter_In. split; [exact H | reflexivity].
Qed.

Lemma brtable_in : forall (ls : list nat) (d k : nat) (e : ast),
  In (nth k ls d, e) (map (fun l : nat => (l, e)) (d :: ls)).
Proof.
  intros ls d k e. apply in_map_iff. exists (nth k ls d). split; [reflexivity |].
  destruct (nth_in_or_default k ls d) as [Hin | ->]; [right; exact Hin | left; reflexivity].
Qed.

Fixpoint seqa (f : node -> ast -> option ares) (ns : list node) (a : ast) : option ares :=
  match ns with
  | [] => Some (Some a, [], [], [])
  | n :: r =>
      match f n a with
      | None => None
      | Some (None, b1, r1, f1) => Some (None, b1, r1, f1)
      | Some (Some a', b1, r1, f1) =>
          match seqa f r a' with
          | None => None
          | Some (nrm, b2, r2, f2) => Some (nrm, b1 ++ b2, r1 ++ r2, f1 ++ f2)
          end
      end
  end.

(* The locals a loop is run on: the entry's, widened by what the branches
   back bring until they bring nothing new; nothing known when the bound is
   spent. Whatever this returns, `an1` checks it. *)
Fixpoint iter (k : nat) (bodyf : list aval -> option ares) (inv : list aval) : list aval :=
  match k with
  | O => []
  | S k' =>
      match bodyf inv with
      | Some (_, brs, _, _) =>
          if forallb (fun e : ast => lle (alocs e) inv) (here brs) then inv
          else iter k' bodyf (fold_right (fun e acc => zipj (alocs e) acc) inv (here brs))
      | None => inv
      end
  end.

Lemma iter_stable : forall k bodyf inv nrm brs rets fs,
  bodyf inv = Some (nrm, brs, rets, fs) ->
  forallb (fun e : ast => lle (alocs e) inv) (here brs) = true ->
  iter (S k) bodyf inv = inv.
Proof. intros k bodyf inv nrm brs rets fs H H0. cbn [iter]. rewrite H, H0. reflexivity. Qed.

Definition init (n : nat) : ast := mkA (map (fun i => Some [SParam i]) (seq 0 n)) [].

Lemma nth_params : forall n b m,
  nth m (map (fun i => Some [SParam i]) (seq b n)) None
  = if (m <? n)%nat then Some [SParam (b + m)] else None.
Proof.
  induction n as [|n IH]; intros b m; [destruct m; reflexivity |].
  cbn [seq map]. destruct m as [|m]; cbn [nth].
  - rewrite Nat.add_0_r. reflexivity.
  - rewrite IH. change (S m <? S n)%nat with (m <? n)%nat. rewrite Nat.add_succ_r. reflexivity.
Qed.

Definition exits (R : ares) : list ast :=
  match R with (nrm, brs, rets, _) => opt nrm ++ map snd brs ++ rets end.

Definition exit_ok (l : list src) (R : ares) : bool :=
  forallb (fun e : ast => ale (top_of e) (Some l)) (exits R).

Section Prov.

(* What the function was entered with in its locals, and what `SFresh`
   stands for. *)
Variable loc0 : Z -> Z.
Variable FR : Z -> Prop.
(* What `SSized n` stands for: what a call of the allocator left when the
   top of the stack it was called on was `n`. *)
Variable FRS : Z -> Z -> Prop.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The allocator. A call of it is not read through a summary: what it leaves
   is `SSized n` when the description has the constant `n` on top of the
   stack, and `SFresh` otherwise. *)
Variable alloc : Z.

(* The summaries: per function, the sources each result is one of. *)
Variable sm : Z -> option (list src).

(* How often a loop's body is run to find the locals it is run on. *)
Variable K : nat.

(* What is asked of the description at an instruction (`None`: refused) and
   what is written down there. It reads the stack only. *)
Variable note : node -> ast -> option (list fact).
Hypothesis Hnote : forall n ls a, note n (mkA ls (astk a)) = note n a.

(* ── what a description says ── *)

Definition is_src (r : src) (v : Z) : Prop :=
  match r with
  | SFresh => FR v
  | SParam i => v = loc0 (Z.of_nat i)
  | SConst c => v = c
  | SSized n => FRS n v
  end.

Definition from (l : list src) (v : Z) : Prop := exists r, In r l /\ is_src r v.

Definition gam (a : aval) (v : Z) : Prop :=
  match a with
  | None => True
  | Some l => from l v
  end.

Lemma ale_sound : forall a b v, ale a b = true -> gam a v -> gam b v.
Proof.
  intros a [lb|] v H G; [| exact I].
  destruct a as [la|]; cbn [ale] in H; [| discriminate H]. cbn [gam] in G |- *.
  destruct G as (r & Hr & Hs). exists r. split; [| exact Hs].
  rewrite forallb_forall in H. exact (mem_src_in r lb (H r Hr)).
Qed.

Lemma ajoin_l : forall a b v, gam a v -> gam (ajoin a b) v.
Proof.
  intros [la|] [lb|] v G; cbn [ajoin gam]; try exact I.
  cbn [gam] in G. destruct G as (r & Hr & Hs). exists r.
  split; [apply in_or_app; left; exact Hr | exact Hs].
Qed.

Lemma ajoin_r : forall a b v, gam b v -> gam (ajoin a b) v.
Proof.
  intros [la|] [lb|] v G; cbn [ajoin gam]; try exact I.
  cbn [gam] in G. destruct G as (r & Hr & Hs). exists r. split; [| exact Hs].
  apply in_or_app. destruct (mem_src r la) eqn:E.
  - left. exact (mem_src_in r la E).
  - right. apply filter_In. split; [exact Hr | rewrite E; reflexivity].
Qed.

(* The locals: every position. The stack: the description's slots, from
   the top; what lies under them is not described. *)
Definition loc_sim (ls : list aval) (loc : Z -> Z) : Prop :=
  forall n, gam (nth n ls None) (loc (Z.of_nat n)).

Fixpoint stk_sim (l : list aval) (st : list Z) : Prop :=
  match l with
  | [] => True
  | a :: r =>
      match st with
      | [] => False
      | v :: w => gam a v /\ stk_sim r w
      end
  end.

Definition sim (a : ast) (s : cst) : Prop :=
  loc_sim (alocs a) (cloc s) /\ stk_sim (astk a) (cstk s).

Lemma zipj_nth_l : forall l1 l2 n v, gam (nth n l1 None) v -> gam (nth n (zipj l1 l2) None) v.
Proof.
  induction l1 as [|a r IH]; intros l2 n v G.
  - cbn [zipj]. destruct n; exact I.
  - destruct l2 as [|b r2]; [cbn [zipj]; destruct n; exact I |].
    cbn [zipj]. destruct n as [|n]; cbn [nth] in G |- *.
    + apply ajoin_l. exact G.
    + apply IH. exact G.
Qed.

Lemma zipj_nth_r : forall l1 l2 n v, gam (nth n l2 None) v -> gam (nth n (zipj l1 l2) None) v.
Proof.
  induction l1 as [|a r IH]; intros l2 n v G.
  - cbn [zipj]. destruct n; exact I.
  - destruct l2 as [|b r2]; [cbn [zipj]; destruct n; exact I |].
    cbn [zipj]. destruct n as [|n]; cbn [nth] in G |- *.
    + apply ajoin_r. exact G.
    + apply IH. exact G.
Qed.

Lemma zipj_stk_l : forall l1 l2 st, stk_sim l1 st -> stk_sim (zipj l1 l2) st.
Proof.
  induction l1 as [|a r IH]; intros l2 st H; [exact I |].
  destruct l2 as [|b r2]; [exact I |].
  cbn [zipj stk_sim] in H |- *. destruct st as [|v w]; [exact H |].
  destruct H as [G H]. split; [apply ajoin_l; exact G | apply IH; exact H].
Qed.

Lemma zipj_stk_r : forall l1 l2 st, stk_sim l2 st -> stk_sim (zipj l1 l2) st.
Proof.
  induction l1 as [|a r IH]; intros l2 st H; [exact I |].
  destruct l2 as [|b r2]; [exact I |].
  cbn [zipj stk_sim] in H |- *. destruct st as [|v w]; [exact H |].
  destruct H as [G H]. split; [apply ajoin_r; exact G | apply IH; exact H].
Qed.

Lemma lle_sound : forall l1 l2 loc, lle l1 l2 = true -> loc_sim l1 loc -> loc_sim l2 loc.
Proof.
  intros l1 l2 loc H S n. exact (ale_sound _ _ _ (lle_nth l2 l1 H n) (S n)).
Qed.

Lemma alook_sim : forall ls loc x, loc_sim ls loc -> gam (alook ls x) (loc x).
Proof.
  intros ls loc x S. unfold alook. destruct (x <? 0) eqn:E; [exact I |].
  apply Z.ltb_ge in E. specialize (S (Z.to_nat x)). rewrite Z2Nat.id in S by exact E. exact S.
Qed.

Lemma aset_sim : forall ls loc x v z,
  loc_sim ls loc -> gam v z -> loc_sim (aset ls x v) (upd_loc loc x z).
Proof.
  intros ls loc x v z S G n. unfold aset, upd_loc. cbv beta. destruct (x <? 0) eqn:E.
  - apply Z.ltb_lt in E. destruct (x =? Z.of_nat n) eqn:E2; [apply Z.eqb_eq in E2; lia | exact (S n)].
  - apply Z.ltb_ge in E. rewrite nth_upd. destruct (x =? Z.of_nat n) eqn:E2.
    + apply Z.eqb_eq in E2. assert (En : Nat.eqb n (Z.to_nat x) = true) by (apply Nat.eqb_eq; lia).
      rewrite En. exact G.
    + apply Z.eqb_neq in E2. assert (En : Nat.eqb n (Z.to_nat x) = false) by (apply Nat.eqb_neq; lia).
      rewrite En. exact (S n).
Qed.

Lemma stk_sim_nth : forall l st k, stk_sim l st -> gam (nth k l None) (nth k st 0).
Proof.
  induction l as [|a r IH]; intros st k H; [destruct k; exact I |].
  destruct st as [|v w]; [exact (False_ind _ H) |]. destruct H as [G H].
  destruct k as [|k]; cbn [nth]; [exact G | exact (IH w k H)].
Qed.

Lemma stk_sim_nth_error : forall l st k v,
  stk_sim l st -> (k < length l)%nat -> nth_error st k = Some v -> gam (nth k l None) v.
Proof.
  induction l as [|a r IH]; intros st k v H Hk E; [cbn in Hk; lia |].
  destruct st as [|c w]; [exact (False_ind _ H) |]. destruct H as [G H].
  destruct k as [|k]; cbn [nth nth_error] in E |- *.
  - injection E as <-. exact G.
  - apply (IH w k v H); [cbn [length] in Hk; lia | exact E].
Qed.

Lemma stk_sim_skipn : forall n l st, stk_sim l st -> stk_sim (skipn n l) (skipn n st).
Proof.
  induction n as [|n IH]; intros l st H; [exact H |].
  destruct l as [|a r]; [exact I |].
  destruct st as [|v w]; [exact (False_ind _ H) |]. destruct H as [_ H]. cbn [skipn]. exact (IH r w H).
Qed.

Lemma stk_sim_tops : forall n b l st (f : nat -> Z),
  stk_sim l st -> stk_sim (repeat (@None (list src)) n ++ l) (map f (seq b n) ++ st).
Proof.
  induction n as [|n IH]; intros b l st f H; [exact H |].
  cbn [repeat seq map app stk_sim]. split; [exact I | apply IH; exact H].
Qed.

Lemma sjoin_l : forall a b s, sim a s -> sim (sjoin a b) s.
Proof.
  intros a b s [Hl Hs]. split.
  - intro n. cbn [sjoin alocs]. apply zipj_nth_l. exact (Hl n).
  - cbn [sjoin astk]. apply zipj_stk_l. exact Hs.
Qed.

Lemma sjoin_r : forall a b s, sim b s -> sim (sjoin a b) s.
Proof.
  intros a b s [Hl Hs]. split.
  - intro n. cbn [sjoin alocs]. apply zipj_nth_r. exact (Hl n).
  - cbn [sjoin astk]. apply zipj_stk_r. exact Hs.
Qed.

Lemma sjoins_sound : forall l e s, In e l -> sim e s -> exists j, sjoins l = Some j /\ sim j s.
Proof.
  induction l as [|e0 r IH]; intros e s Hin Hs; [destruct Hin |].
  cbn [sjoins]. destruct Hin as [-> | Hin].
  - destruct (sjoins r) as [j|].
    + exists (sjoin e j). split; [reflexivity | apply sjoin_l; exact Hs].
    + exists e. split; [reflexivity | exact Hs].
  - destruct (IH e s Hin Hs) as (j & Ej & Hj). rewrite Ej. exists (sjoin e0 j).
    split; [reflexivity | apply sjoin_r; exact Hj].
Qed.

Lemma aleave_sound : forall res oa oc e s',
  sim e s' -> stk_sim oa oc ->
  leave_at res oc s' = OTrap
  \/ exists s2, leave_at res oc s' = ONext s2 /\ sim (aleave res oa e) s2.
Proof.
  intros res oa oc e s' [Hl Hs] Ho. unfold leave_at.
  destruct ((arity res <=? length (cstk s'))%nat) eqn:E; [right | left; reflexivity].
  eexists. split; [reflexivity |]. unfold aleave, top_of. split; [exact Hl |].
  cbn [with_stk cstk astk]. destruct res; cbn [arity] in E |- *; [| exact Ho].
  destruct (cstk s') as [|c w]; [cbn in E; discriminate E |].
  cbn [firstn app stk_sim]. split; [| exact Ho].
  destruct (astk e) as [|v r]; [exact I | exact (proj1 Hs)].
Qed.

Lemma aplain_sound : forall i a a' s s',
  aplain i a = Some a' -> sim a s -> pstep1 uo bo i s = Some s' -> sim a' s'.
Proof.
  intros i [ls st] a' [loc stk m g e] s' Ha [Hl Hs] Hp.
  cbn [alocs astk cloc cstk] in Hl, Hs.
  destruct i; cbn [aplain alocs astk] in Ha; cbn [pstep1 with_stk cloc cstk cmem cglo cev] in Hp.
  - (* nop *) injection Ha as <-. injection Hp as <-. split; assumption.
  - (* local.get *) injection Ha as <-. injection Hp as <-. split; [exact Hl |].
    cbn [astk cstk stk_sim]. split; [exact (alook_sim ls loc x Hl) | exact Hs].
  - (* local.set *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-. destruct Hs as [G Hs].
    split; [exact (aset_sim ls loc x v c Hl G) | exact Hs].
  - (* local.tee *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-. destruct Hs as [G Hs].
    split; [exact (aset_sim ls loc x v c Hl G) | split; [exact G | exact Hs]].
  - (* global.get *) injection Ha as <-. injection Hp as <-. split; [exact Hl | split; [exact I | exact Hs]].
  - (* global.set *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-. split; [exact Hl | exact (proj2 Hs)].
  - (* const *) injection Ha as <-. injection Hp as <-. split; [exact Hl |]. split; [| exact Hs].
    eexists. split; [left; reflexivity | reflexivity].
  - (* float const *) injection Ha as <-. injection Hp as <-. split; [exact Hl | split; [exact I | exact Hs]].
  - (* unary *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-.
    split; [exact Hl | split; [exact I | exact (proj2 Hs)]].
  - (* binary *)
    destruct st as [|v [|v2 r]]; try discriminate Ha. injection Ha as <-.
    destruct stk as [|c [|c2 w]]; try discriminate Hp. injection Hp as <-.
    split; [exact Hl | split; [exact I | exact (proj2 (proj2 Hs))]].
  - (* load *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-.
    split; [exact Hl | split; [exact I | exact (proj2 Hs)]].
  - (* store *)
    destruct st as [|v [|v2 r]]; try discriminate Ha. injection Ha as <-.
    destruct stk as [|c [|c2 w]]; try discriminate Hp. injection Hp as <-.
    split; [exact Hl | exact (proj2 (proj2 Hs))].
  - (* drop *)
    destruct st as [|v r]; [discriminate Ha |]. injection Ha as <-.
    destruct stk as [|c w]; [discriminate Hp |]. injection Hp as <-. split; [exact Hl | exact (proj2 Hs)].
  - (* select *)
    destruct st as [|v [|v2 [|v3 r]]]; try discriminate Ha. injection Ha as <-.
    destruct stk as [|c [|c2 [|c3 w]]]; try discriminate Hp. injection Hp as <-.
    destruct Hs as (_ & G2 & G3 & Hs). split; [exact Hl |]. cbn [astk cstk stk_sim]. split; [| exact Hs].
    destruct (u32 c =? 0); [apply ajoin_r; exact G2 | apply ajoin_l; exact G3].
  - (* memory.copy *)
    destruct st as [|v [|v2 [|v3 r]]]; try discriminate Ha. injection Ha as <-.
    destruct stk as [|c [|c2 [|c3 w]]]; try discriminate Hp. injection Hp as <-.
    split; [exact Hl | exact (proj2 (proj2 (proj2 Hs)))].
  - (* memory.fill *)
    destruct st as [|v [|v2 [|v3 r]]]; try discriminate Ha. injection Ha as <-.
    destruct stk as [|c [|c2 [|c3 w]]]; try discriminate Hp. injection Hp as <-.
    split; [exact Hl | exact (proj2 (proj2 (proj2 Hs)))].
Qed.

(* ── a call ── *)

Definition asrc (np : nat) (st : list aval) (r : src) : aval :=
  match r with
  | SFresh => Some [SFresh]
  | SParam j => if (j <? np)%nat then nth (np - 1 - j) st None else None
  | SConst c => Some [SConst c]
  | SSized n => Some [SSized n]
  end.

(* What a call of the allocator leaves: sized by the constant the
   description has on top of the stack, if it has one. *)
Definition asized (st : list aval) : aval :=
  match st with
  | Some [SConst n] :: _ => Some [SSized n]
  | _ => Some [SFresh]
  end.

Definition acall (x : Z) (np : nat) (st : list aval) : aval :=
  if x =? alloc then asized st
  else
    match sm x with
    | Some l => fold_right (fun r acc => ajoin (asrc np st r) acc) (Some []) l
    | None => None
    end.

Definition pushed (x : Z) (np nr : nat) (st : list aval) : list aval :=
  (if Nat.eqb nr 1 then [acall x np st] else repeat (@None (list src)) nr) ++ skipn np st.

(* What a call of `x` on the stack `stk` left is within `x`'s summary. *)
Definition src_ok (np : nat) (stk : list Z) (v : Z) (r : src) : Prop :=
  match r with
  | SFresh => FR v
  | SParam j => (j < np)%nat -> v = nth (np - 1 - j) stk 0
  | SConst c => v = c
  | SSized n => FRS n v
  end.

Definition call_ok (x : Z) (np : nat) (stk : list Z) (v : Z) : Prop :=
  if x =? alloc then FR v /\ forall n rest, stk = n :: rest -> FRS n v
  else
    match sm x with
    | Some l => exists r, In r l /\ src_ok np stk v r
    | None => True
    end.

Definition calls_ok (cs : list (nat * Z * nat * nat)) (t : trace) : Prop :=
  forall q x np y, In (q, x, np, 1%nat) cs -> In (q, y) t ->
  call_ok x np (cstk y) (oval O (cev y) 0%nat).

Lemma asrc_sound : forall np st stk r v,
  stk_sim st stk -> src_ok np stk v r -> gam (asrc np st r) v.
Proof.
  intros np st stk [|j|c|n] v Hs H; cbn [asrc]; cbn [src_ok] in H.
  - exists SFresh. split; [left; reflexivity | exact H].
  - destruct (j <? np)%nat eqn:E; [| exact I]. apply Nat.ltb_lt in E. rewrite (H E).
    exact (stk_sim_nth st stk (np - 1 - j) Hs).
  - exists (SConst c). split; [left; reflexivity | exact H].
  - exists (SSized n). split; [left; reflexivity | exact H].
Qed.

Lemma asized_sound : forall st stk v,
  FR v -> (forall n rest, stk = n :: rest -> FRS n v) -> stk_sim st stk -> gam (asized st) v.
Proof.
  intros st stk v Hf Hz Hs.
  assert (Hfresh : gam (Some [SFresh]) v) by (exists SFresh; split; [left; reflexivity | exact Hf]).
  unfold asized. destruct st as [|[l|] st']; try exact Hfresh.
  destruct l as [|r l]; [exact Hfresh |].
  destruct r as [|j|n|m]; destruct l as [|r2 l]; try exact Hfresh.
  destruct stk as [|c w]; [destruct Hs |]. destruct Hs as [G _].
  destruct G as (r & [<- | []] & Hv). cbn [is_src] in Hv. subst c.
  exists (SSized n). split; [left; reflexivity | exact (Hz n w eq_refl)].
Qed.

Lemma acall_sound : forall x np st stk v,
  call_ok x np stk v -> stk_sim st stk -> gam (acall x np st) v.
Proof.
  intros x np st stk v H Hs. unfold call_ok in H. unfold acall. destruct (x =? alloc).
  - destruct H as [Hf Hz]. exact (asized_sound st stk v Hf Hz Hs).
  - destruct (sm x) as [l|]; [| exact I].
    destruct H as (r & Hr & Hv). induction l as [|r0 l IH]; [destruct Hr |].
    cbn [fold_right]. destruct Hr as [-> | Hr].
    + apply ajoin_l. exact (asrc_sound np st stk r v Hs Hv).
    + apply ajoin_r. exact (IH Hr).
Qed.

(* ── the tree ── *)

Fixpoint an1 (n : node) (a : ast) : option ares :=
  match note n a with
  | None => None
  | Some f0 =>
      match n with
      | NPlain _ i =>
          match aplain i a with
          | Some a' => Some (Some a', [], [], f0)
          | None => None
          end
      | NBlock _ res body =>
          match seqa an1 body (mkA (alocs a) []) with
          | Some (nrm, brs, rets, fs) =>
              Some (sjoins (map (aleave res (astk a)) (opt nrm ++ here brs)), outer_brs brs, rets, f0 ++ fs)
          | None => None
          end
      | NLoop _ res body =>
          let inv := iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a) in
          if lle (alocs a) inv then
            match seqa an1 body (mkA inv []) with
            | Some (nrm, brs, rets, fs) =>
                if forallb (fun e : ast => lle (alocs e) inv) (here brs)
                then Some (option_map (aleave res (astk a)) nrm, outer_brs brs, rets, f0 ++ fs)
                else None
            | None => None
            end
          else None
      | NIf _ res _ thn els =>
          match astk a with
          | _ :: st =>
              match seqa an1 thn (mkA (alocs a) []), seqa an1 els (mkA (alocs a) []) with
              | Some (n1, b1, r1, f1), Some (n2, b2, r2, f2) =>
                  Some (sjoins (map (aleave res st) ((opt n1 ++ here b1) ++ (opt n2 ++ here b2))),
                        outer_brs b1 ++ outer_brs b2, r1 ++ r2, f0 ++ f1 ++ f2)
              | _, _ => None
              end
          | [] => None
          end
      | NBr _ l => Some (None, [(l, a)], [], f0)
      | NBrIf _ l =>
          match astk a with
          | _ :: st => Some (Some (mkA (alocs a) st), [(l, mkA (alocs a) st)], [], f0)
          | [] => None
          end
      | NBrTable _ ls d =>
          match astk a with
          | _ :: st => Some (None, map (fun l => (l, mkA (alocs a) st)) (d :: ls), [], f0)
          | [] => None
          end
      | NReturn _ => Some (None, [], [a], f0)
      | NUnreachable _ => Some (None, [], [], f0)
      | NCall _ x np nr => Some (Some (mkA (alocs a) (pushed x np nr (astk a))), [], [], f0)
      | NOther _ np nr _ =>
          Some (Some (mkA (alocs a) (repeat (@None (list src)) nr ++ skipn np (astk a))), [], [], f0)
      end
  end.

Lemma an1_block : forall pos res body a,
  an1 (NBlock pos res body) a
  = match note (NBlock pos res body) a with
    | None => None
    | Some f0 =>
        match seqa an1 body (mkA (alocs a) []) with
        | Some (nrm, brs, rets, fs) =>
            Some (sjoins (map (aleave res (astk a)) (opt nrm ++ here brs)), outer_brs brs, rets, f0 ++ fs)
        | None => None
        end
    end.
Proof. reflexivity. Qed.

Lemma an1_loop : forall pos res body a,
  an1 (NLoop pos res body) a
  = match note (NLoop pos res body) a with
    | None => None
    | Some f0 =>
        if lle (alocs a) (iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a)) then
          match seqa an1 body (mkA (iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a)) []) with
          | Some (nrm, brs, rets, fs) =>
              if forallb (fun e : ast =>
                            lle (alocs e) (iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a)))
                         (here brs)
              then Some (option_map (aleave res (astk a)) nrm, outer_brs brs, rets, f0 ++ fs)
              else None
          | None => None
          end
        else None
    end.
Proof. reflexivity. Qed.

Lemma an1_if : forall pos res he thn els a,
  an1 (NIf pos res he thn els) a
  = match note (NIf pos res he thn els) a with
    | None => None
    | Some f0 =>
        match astk a with
        | _ :: st =>
            match seqa an1 thn (mkA (alocs a) []), seqa an1 els (mkA (alocs a) []) with
            | Some (n1, b1, r1, f1), Some (n2, b2, r2, f2) =>
                Some (sjoins (map (aleave res st) ((opt n1 ++ here b1) ++ (opt n2 ++ here b2))),
                      outer_brs b1 ++ outer_brs b2, r1 ++ r2, f0 ++ f1 ++ f2)
            | _, _ => None
            end
        | [] => None
        end
    end.
Proof. reflexivity. Qed.

(* ── what a run of the tree keeps ── *)

Definition post3 (nrm : option ast) (brs : list (nat * ast)) (rets : list ast) (o : outcome) : Prop :=
  match o with
  | ONext s' => exists a', nrm = Some a' /\ sim a' s'
  | OBr l s' => exists a', In (l, a') brs /\ sim a' s'
  | ORet s' => exists a', In a' rets /\ sim a' s'
  | _ => True
  end.

Definition post (R : ares) (o : outcome) : Prop :=
  match R with (nrm, brs, rets, _) => post3 nrm brs rets o end.

(* Every time the run stands at an instruction, a description `note`
   accepted at that instruction holds of the state. *)
Definition noted (t : trace) : Prop :=
  forall p x, In (p, x) t -> exists n a, npos n = p /\ note n a <> None /\ sim a x.

Lemma noted_one : forall n a f0 s, note n a = Some f0 -> sim a s -> noted [(npos n, s)].
Proof.
  intros n a f0 s Hn Hs p x [Hx | []]. injection Hx as <- <-.
  exists n, a. split; [reflexivity |]. split; [rewrite Hn; discriminate | exact Hs].
Qed.

Lemma noted_app : forall t1 t2, noted t1 -> noted t2 -> noted (t1 ++ t2).
Proof.
  intros t1 t2 H1 H2 p x Hx. apply in_app_or in Hx.
  destruct Hx as [Hx | Hx]; [exact (H1 p x Hx) | exact (H2 p x Hx)].
Qed.

Lemma post_leave : forall res oa oc nrm brs rets ob (E : list ast) (B : list (nat * ast)) (Rt : list ast),
  post3 nrm brs rets ob -> stk_sim oa oc ->
  (forall e, In e (opt nrm ++ here brs) -> In e E) ->
  (forall b, In b (outer_brs brs) -> In b B) ->
  (forall e, In e rets -> In e Rt) ->
  post3 (sjoins (map (aleave res oa) E)) B Rt (leave res oc ob).
Proof.
  intros res oa oc nrm brs rets ob E B Rt Hp Ho HE HB HR.
  assert (Hat : forall e s', In e (opt nrm ++ here brs) -> sim e s' ->
                  post3 (sjoins (map (aleave res oa) E)) B Rt (leave_at res oc s')).
  { intros e s' Hin Hs.
    destruct (aleave_sound res oa oc e s' Hs Ho) as [-> | (s2 & -> & H2)]; [exact I |].
    destruct (sjoins_sound (map (aleave res oa) E) (aleave res oa e) s2 (in_map _ _ _ (HE e Hin)) H2)
      as (j & Ej & Hj).
    exists j. split; [exact Ej | exact Hj]. }
  destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [leave]; cbn [post3] in Hp; try exact I.
  - destruct Hp as (a' & -> & Hs). apply (Hat a' s1); [| exact Hs].
    apply in_or_app. left. cbn [opt In]. left. reflexivity.
  - destruct Hp as (a' & Hin & Hs). apply (Hat a' s1); [| exact Hs].
    apply in_or_app. right. exact (here_in _ _ Hin).
  - destruct Hp as (a' & Hin & Hs). exists a'. split; [exact (HB _ (outer_in _ _ _ Hin)) | exact Hs].
  - destruct Hp as (a' & Hin & Hs). exists a'. split; [exact (HR _ Hin) | exact Hs].
Qed.

Lemma pcalls_first : forall n r c, In c (calls1 n) -> In c (calls (n :: r)).
Proof. intros n r c H. unfold calls. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma pcalls_rest : forall n r c, In c (calls r) -> In c (calls (n :: r)).
Proof. intros n r c H. unfold calls in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma pcalls_one : forall n c, In c (calls [n]) -> In c (calls1 n).
Proof. intros n c H. unfold calls in H. cbn [flat_map] in H. rewrite app_nil_r in H. exact H. Qed.

Lemma seqa_one : forall n a nrm brs rets fs,
  an1 n a = Some (nrm, brs, rets, fs) ->
  exists nrm' brs' rets' fs',
    seqa an1 [n] a = Some (nrm', brs', rets', fs')
    /\ forall o, post3 nrm' brs' rets' o -> post3 nrm brs rets o.
Proof.
  intros n a nrm brs rets fs H. cbn [seqa]. rewrite H. destruct nrm as [a'|].
  - exists (Some a'), (brs ++ []), (rets ++ []), (fs ++ []). split; [reflexivity |].
    intros o Hp. rewrite !app_nil_r in Hp. exact Hp.
  - exists None, brs, rets, fs. split; [reflexivity |]. intros o Hp. exact Hp.
Qed.

Definition list_an (f : nat) : Prop :=
  forall ns a R s tr o, seqa an1 ns a = Some R -> sim a s -> run uo bo O f ns s = (tr, o) ->
  calls_ok (calls ns) tr -> post R o /\ noted tr.

Definition node_an (f : nat) : Prop :=
  forall n a R s tr o, an1 n a = Some R -> sim a s -> node_run uo bo O (run uo bo O f) n s = (tr, o) ->
  calls_ok (calls1 n) tr -> post R o /\ noted tr.

Lemma node_an_step : forall f, list_an f -> node_an f.
Proof.
  intros f IH n a R s tr o Ha Hs E Hc.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm].
  - (* not control *)
    cbn [an1] in Ha. destruct (note (NPlain pos i) a) as [f0|] eqn:En; [| discriminate Ha].
    cbn [node_run] in E. injection E as <- <-.
    split; [| exact (noted_one _ a f0 s En Hs)].
    destruct (aplain i a) as [a'|] eqn:Ei; [| discriminate Ha]. injection Ha as <-.
    cbn [post]. destruct (pstep1 uo bo i s) as [s'|] eqn:Ep; [| exact I].
    exists a'. split; [reflexivity | exact (aplain_sound i a a' s s' Ei Hs Ep)].
  - (* a block *)
    rewrite an1_block in Ha. destruct (note (NBlock pos res body) a) as [f0|] eqn:En; [| discriminate Ha].
    destruct (seqa an1 body (mkA (alocs a) [])) as [[[[nrm brs] rets] fs]|] eqn:Eb; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
    destruct (IH body (mkA (alocs a) []) (nrm, brs, rets, fs) (with_stk s []) t ob Eb
                (conj (proj1 Hs) I) Er (fun q x np y Hq Hy => Hc q x np y Hq (or_intror Hy))) as [Hp Hh].
    split.
    + cbn [post] in Hp |- *.
      apply (post_leave res (astk a) (cstk s) nrm brs rets ob); [exact Hp | exact (proj2 Hs) | | |];
        intros e He; exact He.
    + exact (noted_app [(pos, s)] t (noted_one _ a f0 s En Hs) Hh).
  - (* a loop *)
    rewrite an1_loop in Ha. destruct (note (NLoop pos res body) a) as [f0|] eqn:En; [| discriminate Ha].
    remember (iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a)) as inv eqn:Einv.
    destruct (lle (alocs a) inv) eqn:Hle; [| discriminate Ha].
    destruct (seqa an1 body (mkA inv [])) as [[[[nrm brs] rets] fs]|] eqn:Eb; [| discriminate Ha].
    destruct (forallb (fun e : ast => lle (alocs e) inv) (here brs)) eqn:Hback; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Er.
    assert (Hpre : exists rest0, tr = (pos, s) :: t ++ rest0).
    { destruct ob as [s1 | [|l] s1 | s1 | |]; try (injection E as <- _; exists []; rewrite app_nil_r; reflexivity).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2].
      injection E as <- _. exists t2. reflexivity. }
    assert (Hcb : calls_ok (calls body) t).
    { destruct Hpre as [rest0 ->]. intros q x np y Hq Hy. apply (Hc q x np y Hq).
      right. apply in_or_app. left. exact Hy. }
    destruct (IH body (mkA inv []) (nrm, brs, rets, fs) (with_stk s []) t ob Eb
                (conj (lle_sound _ _ _ Hle (proj1 Hs)) I) Er Hcb) as [Hp Hh].
    cbn [post] in Hp |- *.
    destruct ob as [s1 | [|l] s1 | s1 | |].
    2: { (* a branch to the loop: its body again *)
         destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2] eqn:E2.
         injection E as <- <-.
         cbn [post3] in Hp. destruct Hp as (e & Hin & He).
         assert (Hinv : loc_sim inv (cloc s1)).
         { rewrite forallb_forall in Hback. exact (lle_sound _ _ _ (Hback e (here_in _ _ Hin)) (proj1 He)). }
         assert (Ha2 : an1 (NLoop pos res body) (mkA inv (astk a))
                       = Some (option_map (aleave res (astk a)) nrm, outer_brs brs, rets, f0 ++ fs)).
         { rewrite an1_loop. rewrite (Hnote (NLoop pos res body) inv a), En. cbn [alocs astk].
           rewrite (iter_stable K (fun i => seqa an1 body (mkA i [])) inv nrm brs rets fs Eb Hback).
           rewrite lle_refl, Eb, Hback. reflexivity. }
         destruct (seqa_one _ _ _ _ _ _ Ha2) as (nrm' & brs' & rets' & fs' & ER' & HR').
         assert (Hc2 : calls_ok (calls [NLoop pos res body]) t2).
         { intros q x np y Hq Hy. apply (Hc q x np y (pcalls_one _ _ Hq)).
           right. apply in_or_app. right. exact Hy. }
         destruct (IH [NLoop pos res body] (mkA inv (astk a)) (nrm', brs', rets', fs')
                     (with_stk s1 (cstk s)) t2 o2 ER' (conj Hinv (proj2 Hs)) E2 Hc2) as [Hp2 Hh2].
         split; [exact (HR' o2 Hp2) |].
         apply (noted_app [(pos, s)] (t ++ t2) (noted_one _ a f0 s En Hs)). exact (noted_app t t2 Hh Hh2). }
    all: injection E as <- <-; (split; [| exact (noted_app [(pos, s)] t (noted_one _ a f0 s En Hs) Hh)]);
      cbn [leave]; cbn [post3] in Hp; try exact I.
    + destruct Hp as (e & -> & He). cbn [option_map].
      destruct (aleave_sound res (astk a) (cstk s) e s1 He (proj2 Hs)) as [-> | (s2 & -> & H2)]; [exact I |].
      exists (aleave res (astk a) e). split; [reflexivity | exact H2].
    + destruct Hp as (e & Hin & He). exists e. split; [exact (outer_in _ _ _ Hin) | exact He].
    + destruct Hp as (e & Hin & He). exists e. split; [exact Hin | exact He].
  - (* an if *)
    rewrite an1_if in Ha. destruct (note (NIf pos res he thn els) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_one _ a f0 s En Hs) as Hn0.
    pose proof Hs as [Hl Hk].
    destruct (astk a) as [|ac sta]; [discriminate Ha |].
    destruct (seqa an1 thn (mkA (alocs a) [])) as [[[[n1 b1] r1] f1]|] eqn:E1; [| discriminate Ha].
    destruct (seqa an1 els (mkA (alocs a) [])) as [[[[n2 b2] r2] f2]|] eqn:E2; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st]; [exact (False_ind _ Hk) |]. destruct Hk as [_ Hk].
    destruct (u32 c =? 0).
    + destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
      destruct (IH els (mkA (alocs a) []) (n2, b2, r2, f2) (with_stk s []) t ob E2 (conj Hl I) Er
                  (fun q x np y Hq Hy => Hc q x np y (in_or_app _ _ _ (or_intror Hq)) (or_intror Hy)))
        as [Hp Hh].
      split; [| exact (noted_app [(pos, s)] t Hn0 Hh)].
      cbn [post] in Hp |- *. apply (post_leave res sta st n2 b2 r2 ob); [exact Hp | exact Hk | | |].
      * intros e He. apply in_or_app. right. exact He.
      * intros b Hb. apply in_or_app. right. exact Hb.
      * intros e He. apply in_or_app. right. exact He.
    + destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
      destruct (IH thn (mkA (alocs a) []) (n1, b1, r1, f1) (with_stk s []) t ob E1 (conj Hl I) Er
                  (fun q x np y Hq Hy => Hc q x np y (in_or_app _ _ _ (or_introl Hq)) (or_intror Hy)))
        as [Hp Hh].
      split; [| exact (noted_app [(pos, s)] t Hn0 Hh)].
      cbn [post] in Hp |- *. apply (post_leave res sta st n1 b1 r1 ob); [exact Hp | exact Hk | | |].
      * intros e He. apply in_or_app. left. exact He.
      * intros b Hb. apply in_or_app. left. exact Hb.
      * intros e He. apply in_or_app. left. exact He.
  - (* br *)
    cbn [an1] in Ha. destruct (note (NBr pos lb) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_one _ a f0 s En Hs)].
    exists a. split; [left; reflexivity | exact Hs].
  - (* br_if *)
    cbn [an1] in Ha. destruct (note (NBrIf pos lb) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_one _ a f0 s En Hs) as Hn0. destruct Hs as [Hl Hk].
    destruct (astk a) as [|ac sta]; [discriminate Ha |]. injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st]; [exact (False_ind _ Hk) |]. destruct Hk as [_ Hk].
    assert (Hs' : sim (mkA (alocs a) sta) (with_stk s st)) by (split; [exact Hl | exact Hk]).
    destruct (u32 c =? 0); injection E as <- <-; (split; [| exact Hn0]).
    + exists (mkA (alocs a) sta). split; [reflexivity | exact Hs'].
    + exists (mkA (alocs a) sta). split; [left; reflexivity | exact Hs'].
  - (* br_table *)
    cbn [an1] in Ha. destruct (note (NBrTable pos ls d) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_one _ a f0 s En Hs) as Hn0. destruct Hs as [Hl Hk].
    destruct (astk a) as [|ac sta]; [discriminate Ha |]. injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st]; [exact (False_ind _ Hk) |]. destruct Hk as [_ Hk].
    injection E as <- <-. split; [| exact Hn0].
    exists (mkA (alocs a) sta). split; [exact (brtable_in ls d _ _) | split; [exact Hl | exact Hk]].
  - (* return *)
    cbn [an1] in Ha. destruct (note (NReturn pos) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_one _ a f0 s En Hs)].
    exists a. split; [left; reflexivity | exact Hs].
  - (* unreachable *)
    cbn [an1] in Ha. destruct (note (NUnreachable pos) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [exact I | exact (noted_one _ a f0 s En Hs)].
  - (* a call *)
    cbn [an1] in Ha. destruct (note (NCall pos fx np nr) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_one _ a f0 s En Hs)].
    cbn [post post3]. destruct (np <=? length (cstk s))%nat; [| exact I].
    eexists. split; [reflexivity |]. destruct Hs as [Hl Hk]. split; [exact Hl |].
    cbn [astk cstk]. unfold pushed, results.
    destruct (Nat.eqb nr 1) eqn:Enr.
    + apply Nat.eqb_eq in Enr. subst nr. cbn [seq map app stk_sim]. split.
      * apply (acall_sound fx np (astk a) (cstk s)); [| exact Hk].
        apply (Hc pos fx np s); left; reflexivity.
      * exact (stk_sim_skipn np _ _ Hk).
    + apply stk_sim_tops. exact (stk_sim_skipn np _ _ Hk).
  - (* another instruction *)
    cbn [an1] in Ha. destruct (note (NOther pos np nr wm) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_one _ a f0 s En Hs)].
    cbn [post post3]. destruct (np <=? length (cstk s))%nat; [| exact I].
    eexists. split; [reflexivity |]. destruct Hs as [Hl Hk]. split; [exact Hl |].
    cbn [astk cstk]. unfold results. apply stk_sim_tops. exact (stk_sim_skipn np _ _ Hk).
Qed.

Lemma an_fuel : forall f, list_an f.
Proof.
  induction f as [|f IH]; intros ns a R s tr o Ha Hs E Hc.
  - cbn [run] in E. injection E as <- <-.
    split; [destruct R as [[[nrm brs] rets] fs]; exact I | intros p x []].
  - destruct ns as [|n r].
    + cbn [run] in E. injection E as <- <-. cbn [seqa] in Ha. injection Ha as <-.
      split; [exists a; split; [reflexivity | exact Hs] | intros p x []].
    + cbn [run] in E. cbn [seqa] in Ha.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct (an1 n a) as [[[[nrm1 b1] r1] f1]|] eqn:A1; [| discriminate Ha].
      destruct o1 as [s1 | l1 s1 | s1 | |].
      * (* it goes on *)
        destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection E as <- <-.
        destruct (node_an_step f IH n a (nrm1, b1, r1, f1) s t1 (ONext s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) (in_or_app _ _ _ (or_introl Hy))))
          as [Hp1 Hh1].
        cbn [post post3] in Hp1. destruct Hp1 as (a1 & -> & Hs1).
        destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|] eqn:A2; [| discriminate Ha]. injection Ha as <-.
        destruct (IH r a1 (nrm2, b2, r2, f2) s1 t2 o2 A2 Hs1 E2
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_rest _ _ _ Hq) (in_or_app _ _ _ (or_intror Hy))))
          as [Hp2 Hh2].
        split; [| exact (noted_app t1 t2 Hh1 Hh2)].
        cbn [post] in Hp2 |- *. destruct o2 as [s2 | l2 s2 | s2 | |]; cbn [post3] in Hp2 |- *; try exact I.
        -- exact Hp2.
        -- destruct Hp2 as (e & Hin & He). exists e. split; [apply in_or_app; right; exact Hin | exact He].
        -- destruct Hp2 as (e & Hin & He). exists e. split; [apply in_or_app; right; exact Hin | exact He].
      * (* a branch *)
        injection E as <- <-.
        destruct (node_an_step f IH n a (nrm1, b1, r1, f1) s t1 (OBr l1 s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [Hp1 Hh1].
        split; [| exact Hh1]. cbn [post post3] in Hp1. destruct Hp1 as (e & Hin & He).
        destruct nrm1 as [a1|].
        -- destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|]; [| discriminate Ha]. injection Ha as <-.
           exists e. split; [apply in_or_app; left; exact Hin | exact He].
        -- injection Ha as <-. exists e. split; [exact Hin | exact He].
      * (* a return *)
        injection E as <- <-.
        destruct (node_an_step f IH n a (nrm1, b1, r1, f1) s t1 (ORet s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [Hp1 Hh1].
        split; [| exact Hh1]. cbn [post post3] in Hp1. destruct Hp1 as (e & Hin & He).
        destruct nrm1 as [a1|].
        -- destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|]; [| discriminate Ha]. injection Ha as <-.
           exists e. split; [apply in_or_app; left; exact Hin | exact He].
        -- injection Ha as <-. exists e. split; [exact Hin | exact He].
      * injection E as <- <-.
        destruct (node_an_step f IH n a (nrm1, b1, r1, f1) s t1 OTrap A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [_ Hh1].
        split; [destruct R as [[[nrm brs] rets] fs]; exact I | exact Hh1].
      * injection E as <- <-.
        destruct (node_an_step f IH n a (nrm1, b1, r1, f1) s t1 OFuel A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [_ Hh1].
        split; [destruct R as [[[nrm brs] rets] fs]; exact I | exact Hh1].
Qed.

Lemma init_sim : forall n s, (forall i, cloc s (Z.of_nat i) = loc0 (Z.of_nat i)) -> sim (init n) s.
Proof.
  intros n s H. split; [| exact I]. intro m. cbn [init alocs]. rewrite nth_params.
  destruct (m <? n)%nat; [| exact I]. exists (SParam m). split; [left; reflexivity | exact (H m)].
Qed.

Lemma exit_sound : forall R o sf l v rest,
  post R o -> outst o sf -> exit_ok l R = true -> cstk sf = v :: rest -> from l v.
Proof.
  intros [[[nrm brs] rets] fs] o sf l v rest Hp Ho Hx Hk. cbn [post] in Hp.
  assert (He : exists e, In e (exits (nrm, brs, rets, fs)) /\ sim e sf).
  { cbn [exits].
    destruct o as [s1 | l1 s1 | s1 | |]; cbn [outst] in Ho; try contradiction; subst s1;
      cbn [post3] in Hp; destruct Hp as (e & Hin & He); exists e; (split; [| exact He]).
    - subst nrm. apply in_or_app. left. cbn [opt In]. left. reflexivity.
    - apply in_or_app. right. apply in_or_app. left. apply in_map_iff. exists (l1, e).
      split; [reflexivity | exact Hin].
    - apply in_or_app. right. apply in_or_app. right. exact Hin. }
  destruct He as (e & Hin & [_ Hs]).
  unfold exit_ok in Hx. rewrite forallb_forall in Hx. specialize (Hx e Hin). unfold top_of in Hx.
  destruct (astk e) as [|a r]; [discriminate Hx |]. rewrite Hk in Hs. destruct Hs as [G _].
  exact (ale_sound a (Some l) v Hx G).
Qed.

Theorem frame_prov : forall tree n R fuel s tr o,
  seqa an1 tree (init n) = Some R ->
  (forall i, cloc s (Z.of_nat i) = loc0 (Z.of_nat i)) ->
  run uo bo O fuel tree s = (tr, o) ->
  calls_ok (calls tree) tr ->
  noted tr
  /\ forall l sf v rest, outst o sf -> exit_ok l R = true -> cstk sf = v :: rest -> from l v.
Proof.
  intros tree n R fuel s tr o Ha H0 E Hc.
  destruct (an_fuel fuel tree (init n) R s tr o Ha (init_sim n s H0) E Hc) as [Hp Hh].
  split; [exact Hh |]. intros l sf v rest Ho Hx Hk. exact (exit_sound R o sf l v rest Hp Ho Hx Hk).
Qed.

(* ── up to a state ──

   `frame_prov` asks an answer of every call the run comes to. A machine may
   stop inside a call: that call has no answer, and nor have the calls after
   it. Here the same is said of the states the run has come to while it had
   made at most `N` calls, and only the calls answered by then are asked
   about. Of a state that has made more, and of what the run ends in when
   that has made more, nothing is said. *)

Section Upto.

Variable N : nat.

Definition olive (o : outcome) : Prop :=
  match o with
  | ONext s' => (cev s' <= N)%nat
  | OBr _ s' => (cev s' <= N)%nat
  | ORet s' => (cev s' <= N)%nat
  | _ => True
  end.

Definition calls_ok_upto (cs : list (nat * Z * nat * nat)) (t : trace) : Prop :=
  forall q x np y, In (q, x, np, 1%nat) cs -> In (q, y) t -> (S (cev y) <= N)%nat ->
  call_ok x np (cstk y) (oval O (cev y) 0%nat).

Definition noted_upto (t : trace) : Prop :=
  forall p x, In (p, x) t -> (cev x <= N)%nat -> exists n a, npos n = p /\ note n a <> None /\ sim a x.

Lemma noted_upto_one : forall n a f0 s,
  note n a = Some f0 -> ((cev s <= N)%nat -> sim a s) -> noted_upto [(npos n, s)].
Proof.
  intros n a f0 s Hn Hs p x [Hx | []] Hl. injection Hx as <- <-.
  exists n, a. split; [reflexivity |]. split; [rewrite Hn; discriminate | exact (Hs Hl)].
Qed.

Lemma noted_upto_app : forall t1 t2, noted_upto t1 -> noted_upto t2 -> noted_upto (t1 ++ t2).
Proof.
  intros t1 t2 H1 H2 p x Hx Hl. apply in_app_or in Hx.
  destruct Hx as [Hx | Hx]; [exact (H1 p x Hx Hl) | exact (H2 p x Hx Hl)].
Qed.

Lemma olive_leave_at : forall res oc s1,
  olive (leave_at res oc s1) -> leave_at res oc s1 = OTrap \/ (cev s1 <= N)%nat.
Proof.
  intros res oc s1 H. unfold leave_at in *.
  destruct (arity res <=? length (cstk s1))%nat; [right; exact H | left; reflexivity].
Qed.

(* A list that ended in a state that had made at most `N` calls was entered
   in one. *)
Lemma run_end_upto : forall f ns s t o sb,
  run uo bo O f ns s = (t, o) -> outst o sb -> (cev sb <= N)%nat -> (cev s <= N)%nat.
Proof.
  intros f ns s t o sb E Ho Hl.
  destruct (run_calls_rise uo bo O f ns s t o E) as (_ & _ & H3 & _). specialize (H3 sb Ho). lia.
Qed.

Lemma post_leave_upto : forall res oa oc nrm brs rets ob (E : list ast) (B : list (nat * ast)) (Rt : list ast),
  (olive ob -> post3 nrm brs rets ob) ->
  (forall sb, outst ob sb -> (cev sb <= N)%nat -> stk_sim oa oc) ->
  (forall e, In e (opt nrm ++ here brs) -> In e E) ->
  (forall b, In b (outer_brs brs) -> In b B) ->
  (forall e, In e rets -> In e Rt) ->
  olive (leave res oc ob) -> post3 (sjoins (map (aleave res oa) E)) B Rt (leave res oc ob).
Proof.
  intros res oa oc nrm brs rets ob E B Rt Hp Ho HE HB HR Hol.
  destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [leave] in Hol |- *.
  - destruct (olive_leave_at res oc s1 Hol) as [Et | Hl]; [rewrite Et; exact I |].
    exact (post_leave res oa oc nrm brs rets (ONext s1) E B Rt (Hp Hl) (Ho s1 eq_refl Hl) HE HB HR).
  - destruct (olive_leave_at res oc s1 Hol) as [Et | Hl]; [rewrite Et; exact I |].
    exact (post_leave res oa oc nrm brs rets (OBr 0%nat s1) E B Rt (Hp Hl) (Ho s1 eq_refl Hl) HE HB HR).
  - exact (post_leave res oa oc nrm brs rets (OBr (S l) s1) E B Rt (Hp Hol) (Ho s1 eq_refl Hol) HE HB HR).
  - exact (post_leave res oa oc nrm brs rets (ORet s1) E B Rt (Hp Hol) (Ho s1 eq_refl Hol) HE HB HR).
  - exact I.
  - exact I.
Qed.

Definition list_up (f : nat) : Prop :=
  forall ns a R s tr o, seqa an1 ns a = Some R -> ((cev s <= N)%nat -> sim a s) ->
  run uo bo O f ns s = (tr, o) -> calls_ok_upto (calls ns) tr ->
  (olive o -> post R o) /\ noted_upto tr.

Definition node_up (f : nat) : Prop :=
  forall n a R s tr o, an1 n a = Some R -> ((cev s <= N)%nat -> sim a s) ->
  node_run uo bo O (run uo bo O f) n s = (tr, o) -> calls_ok_upto (calls1 n) tr ->
  (olive o -> post R o) /\ noted_upto tr.

Lemma node_up_step : forall f, list_up f -> node_up f.
Proof.
  intros f IH n a R s tr o Ha Hs E Hc.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm].
  - (* not control *)
    cbn [an1] in Ha. destruct (note (NPlain pos i) a) as [f0|] eqn:En; [| discriminate Ha].
    cbn [node_run] in E. injection E as <- <-.
    split; [| exact (noted_upto_one _ a f0 s En Hs)].
    destruct (aplain i a) as [a'|] eqn:Ei; [| discriminate Ha]. injection Ha as <-.
    cbn [post]. destruct (pstep1 uo bo i s) as [s'|] eqn:Ep; [| intros _; exact I].
    intro Hol. cbn [olive] in Hol. rewrite (pstep1_cev uo bo i s s' Ep) in Hol.
    exists a'. split; [reflexivity | exact (aplain_sound i a a' s s' Ei (Hs Hol) Ep)].
  - (* a block *)
    rewrite an1_block in Ha. destruct (note (NBlock pos res body) a) as [f0|] eqn:En; [| discriminate Ha].
    destruct (seqa an1 body (mkA (alocs a) [])) as [[[[nrm brs] rets] fs]|] eqn:Eb; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
    destruct (IH body (mkA (alocs a) []) (nrm, brs, rets, fs) (with_stk s []) t ob Eb
                (fun Hl => conj (proj1 (Hs Hl)) I) Er (fun q x np y Hq Hy => Hc q x np y Hq (or_intror Hy))) as [Hp Hh].
    split.
    + cbn [post] in Hp |- *.
      apply (post_leave_upto res (astk a) (cstk s) nrm brs rets ob); [exact Hp | | | |];
        try (intros e He; exact He).
      intros sb Hsb Hl. exact (proj2 (Hs (run_end_upto f body (with_stk s []) t ob sb Er Hsb Hl))).
    + exact (noted_upto_app [(pos, s)] t (noted_upto_one _ a f0 s En Hs) Hh).
  - (* a loop *)
    rewrite an1_loop in Ha. destruct (note (NLoop pos res body) a) as [f0|] eqn:En; [| discriminate Ha].
    remember (iter (S K) (fun i => seqa an1 body (mkA i [])) (alocs a)) as inv eqn:Einv.
    destruct (lle (alocs a) inv) eqn:Hle; [| discriminate Ha].
    destruct (seqa an1 body (mkA inv [])) as [[[[nrm brs] rets] fs]|] eqn:Eb; [| discriminate Ha].
    destruct (forallb (fun e : ast => lle (alocs e) inv) (here brs)) eqn:Hback; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Er.
    assert (Hpre : exists rest0, tr = (pos, s) :: t ++ rest0).
    { destruct ob as [s1 | [|l] s1 | s1 | |]; try (injection E as <- _; exists []; rewrite app_nil_r; reflexivity).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2].
      injection E as <- _. exists t2. reflexivity. }
    assert (Hcb : calls_ok_upto (calls body) t).
    { destruct Hpre as [rest0 ->]. intros q x np y Hq Hy. apply (Hc q x np y Hq).
      right. apply in_or_app. left. exact Hy. }
    destruct (IH body (mkA inv []) (nrm, brs, rets, fs) (with_stk s []) t ob Eb
                (fun Hl => conj (lle_sound _ _ _ Hle (proj1 (Hs Hl))) I) Er Hcb) as [Hp Hh].
    assert (Hin_s : forall sb, outst ob sb -> (cev sb <= N)%nat -> (cev s <= N)%nat).
    { intros sb Hsb Hl. exact (run_end_upto f body (with_stk s []) t ob sb Er Hsb Hl). }
    cbn [post] in Hp |- *.
    destruct ob as [s1 | [|l] s1 | s1 | |].
    2: { (* a branch to the loop: its body again *)
         destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2] eqn:E2.
         injection E as <- <-.
         cbn [post3 olive] in Hp.
         assert (Ha2 : an1 (NLoop pos res body) (mkA inv (astk a))
                       = Some (option_map (aleave res (astk a)) nrm, outer_brs brs, rets, f0 ++ fs)).
         { rewrite an1_loop. rewrite (Hnote (NLoop pos res body) inv a), En. cbn [alocs astk].
           rewrite (iter_stable K (fun i => seqa an1 body (mkA i [])) inv nrm brs rets fs Eb Hback).
           rewrite lle_refl, Eb, Hback. reflexivity. }
         destruct (seqa_one _ _ _ _ _ _ Ha2) as (nrm' & brs' & rets' & fs' & ER' & HR').
         assert (Hc2 : calls_ok_upto (calls [NLoop pos res body]) t2).
         { intros q x np y Hq Hy. apply (Hc q x np y (pcalls_one _ _ Hq)).
           right. apply in_or_app. right. exact Hy. }
         assert (Hs2 : (cev (with_stk s1 (cstk s)) <= N)%nat -> sim (mkA inv (astk a)) (with_stk s1 (cstk s))).
         { intro Hl. cbn [with_stk cev] in Hl. destruct (Hp Hl) as (e & Hin & He). split.
           - rewrite forallb_forall in Hback. exact (lle_sound _ _ _ (Hback e (here_in _ _ Hin)) (proj1 He)).
           - exact (proj2 (Hs (Hin_s s1 eq_refl Hl))). }
         destruct (IH [NLoop pos res body] (mkA inv (astk a)) (nrm', brs', rets', fs')
                     (with_stk s1 (cstk s)) t2 o2 ER' Hs2 E2 Hc2) as [Hp2 Hh2].
         split; [intro Hol; exact (HR' o2 (Hp2 Hol)) |].
         apply (noted_upto_app [(pos, s)] (t ++ t2) (noted_upto_one _ a f0 s En Hs)).
         exact (noted_upto_app t t2 Hh Hh2). }
    all: injection E as <- <-;
      (split; [| exact (noted_upto_app [(pos, s)] t (noted_upto_one _ a f0 s En Hs) Hh)]);
      cbn [leave]; cbn [post3 olive] in Hp; try (intros _; exact I).
    + intro Hol. destruct (olive_leave_at res (cstk s) s1 Hol) as [Et | Hl]; [rewrite Et; exact I |].
      destruct (Hp Hl) as (e & -> & He). cbn [option_map].
      destruct (aleave_sound res (astk a) (cstk s) e s1 He (proj2 (Hs (Hin_s s1 eq_refl Hl))))
        as [-> | (s2 & -> & H2)]; [exact I |].
      exists (aleave res (astk a) e). split; [reflexivity | exact H2].
    + intro Hol. destruct (Hp Hol) as (e & Hin & He). exists e. split; [exact (outer_in _ _ _ Hin) | exact He].
    + intro Hol. destruct (Hp Hol) as (e & Hin & He). exists e. split; [exact Hin | exact He].
  - (* an if *)
    rewrite an1_if in Ha. destruct (note (NIf pos res he thn els) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_upto_one _ a f0 s En Hs) as Hn0.
    destruct (astk a) as [|ac sta] eqn:Eas; [discriminate Ha |].
    destruct (seqa an1 thn (mkA (alocs a) [])) as [[[[n1 b1] r1] f1]|] eqn:E1; [| discriminate Ha].
    destruct (seqa an1 els (mkA (alocs a) [])) as [[[[n2 b2] r2] f2]|] eqn:E2; [| discriminate Ha].
    injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st] eqn:Ecs.
    { injection E as <- <-. split; [intros _; exact I | exact Hn0]. }
    assert (Hk : (cev s <= N)%nat -> stk_sim sta st).
    { intro Hl. pose proof (proj2 (Hs Hl)) as Hk. rewrite Eas, Ecs in Hk. exact (proj2 Hk). }
    destruct (u32 c =? 0).
    + destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
      destruct (IH els (mkA (alocs a) []) (n2, b2, r2, f2) (with_stk s []) t ob E2
                  (fun Hl => conj (proj1 (Hs Hl)) I) Er
                  (fun q x np y Hq Hy => Hc q x np y (in_or_app _ _ _ (or_intror Hq)) (or_intror Hy)))
        as [Hp Hh].
      split; [| exact (noted_upto_app [(pos, s)] t Hn0 Hh)].
      cbn [post] in Hp |- *. apply (post_leave_upto res sta st n2 b2 r2 ob); [exact Hp | | | |].
      * intros sb Hsb Hl. exact (Hk (run_end_upto f els (with_stk s []) t ob sb Er Hsb Hl)).
      * intros e He. apply in_or_app. right. exact He.
      * intros b Hb. apply in_or_app. right. exact Hb.
      * intros e He. apply in_or_app. right. exact He.
    + destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Er. injection E as <- <-.
      destruct (IH thn (mkA (alocs a) []) (n1, b1, r1, f1) (with_stk s []) t ob E1
                  (fun Hl => conj (proj1 (Hs Hl)) I) Er
                  (fun q x np y Hq Hy => Hc q x np y (in_or_app _ _ _ (or_introl Hq)) (or_intror Hy)))
        as [Hp Hh].
      split; [| exact (noted_upto_app [(pos, s)] t Hn0 Hh)].
      cbn [post] in Hp |- *. apply (post_leave_upto res sta st n1 b1 r1 ob); [exact Hp | | | |].
      * intros sb Hsb Hl. exact (Hk (run_end_upto f thn (with_stk s []) t ob sb Er Hsb Hl)).
      * intros e He. apply in_or_app. left. exact He.
      * intros b Hb. apply in_or_app. left. exact Hb.
      * intros e He. apply in_or_app. left. exact He.
  - (* br *)
    cbn [an1] in Ha. destruct (note (NBr pos lb) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_upto_one _ a f0 s En Hs)].
    intro Hol. exists a. split; [left; reflexivity | exact (Hs Hol)].
  - (* br_if *)
    cbn [an1] in Ha. destruct (note (NBrIf pos lb) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_upto_one _ a f0 s En Hs) as Hn0.
    destruct (astk a) as [|ac sta] eqn:Eas; [discriminate Ha |]. injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st] eqn:Ecs.
    { injection E as <- <-. split; [intros _; exact I | exact Hn0]. }
    assert (Hs' : (cev s <= N)%nat -> sim (mkA (alocs a) sta) (with_stk s st)).
    { intro Hl. destruct (Hs Hl) as [Hl0 Hk]. rewrite Eas, Ecs in Hk. split; [exact Hl0 | exact (proj2 Hk)]. }
    destruct (u32 c =? 0); injection E as <- <-; (split; [| exact Hn0]); intro Hol.
    + exists (mkA (alocs a) sta). split; [reflexivity | exact (Hs' Hol)].
    + exists (mkA (alocs a) sta). split; [left; reflexivity | exact (Hs' Hol)].
  - (* br_table *)
    cbn [an1] in Ha. destruct (note (NBrTable pos ls d) a) as [f0|] eqn:En; [| discriminate Ha].
    pose proof (noted_upto_one _ a f0 s En Hs) as Hn0.
    destruct (astk a) as [|ac sta] eqn:Eas; [discriminate Ha |]. injection Ha as <-.
    cbn [node_run] in E.
    destruct (cstk s) as [|c st] eqn:Ecs.
    { injection E as <- <-. split; [intros _; exact I | exact Hn0]. }
    injection E as <- <-. split; [| exact Hn0]. intro Hol.
    destruct (Hs Hol) as [Hl0 Hk]. rewrite Eas, Ecs in Hk.
    exists (mkA (alocs a) sta). split; [exact (brtable_in ls d _ _) | split; [exact Hl0 | exact (proj2 Hk)]].
  - (* return *)
    cbn [an1] in Ha. destruct (note (NReturn pos) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_upto_one _ a f0 s En Hs)].
    intro Hol. exists a. split; [left; reflexivity | exact (Hs Hol)].
  - (* unreachable *)
    cbn [an1] in Ha. destruct (note (NUnreachable pos) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-.
    split; [intros _; exact I | exact (noted_upto_one _ a f0 s En Hs)].
  - (* a call: asked about only when it was answered by then *)
    cbn [an1] in Ha. destruct (note (NCall pos fx np nr) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_upto_one _ a f0 s En Hs)].
    cbn [post post3]. destruct (np <=? length (cstk s))%nat; [| intros _; exact I].
    intro Hol. cbn [olive cev] in Hol.
    assert (Hls : (cev s <= N)%nat) by lia.
    eexists. split; [reflexivity |]. destruct (Hs Hls) as [Hl Hk]. split; [exact Hl |].
    cbn [astk cstk]. unfold pushed, results.
    destruct (Nat.eqb nr 1) eqn:Enr.
    + apply Nat.eqb_eq in Enr. subst nr. cbn [seq map app stk_sim]. split.
      * apply (acall_sound fx np (astk a) (cstk s)); [| exact Hk].
        apply (Hc pos fx np s); [left; reflexivity | left; reflexivity | exact Hol].
      * exact (stk_sim_skipn np _ _ Hk).
    + apply stk_sim_tops. exact (stk_sim_skipn np _ _ Hk).
  - (* another instruction *)
    cbn [an1] in Ha. destruct (note (NOther pos np nr wm) a) as [f0|] eqn:En; [| discriminate Ha]. injection Ha as <-.
    cbn [node_run] in E. injection E as <- <-. split; [| exact (noted_upto_one _ a f0 s En Hs)].
    cbn [post post3]. destruct (np <=? length (cstk s))%nat; [| intros _; exact I].
    intro Hol. cbn [olive cev] in Hol.
    assert (Hls : (cev s <= N)%nat) by lia.
    eexists. split; [reflexivity |]. destruct (Hs Hls) as [Hl Hk]. split; [exact Hl |].
    cbn [astk cstk]. unfold results. apply stk_sim_tops. exact (stk_sim_skipn np _ _ Hk).
Qed.

Lemma up_fuel : forall f, list_up f.
Proof.
  induction f as [|f IH]; intros ns a R s tr o Ha Hs E Hc.
  - cbn [run] in E. injection E as <- <-.
    split; [intros _; destruct R as [[[nrm brs] rets] fs]; exact I | intros p x []].
  - destruct ns as [|n r].
    + cbn [run] in E. injection E as <- <-. cbn [seqa] in Ha. injection Ha as <-.
      split; [intro Hol; exists a; split; [reflexivity | exact (Hs Hol)] | intros p x []].
    + cbn [run] in E. cbn [seqa] in Ha.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct (an1 n a) as [[[[nrm1 b1] r1] f1]|] eqn:A1; [| discriminate Ha].
      destruct o1 as [s1 | l1 s1 | s1 | |].
      * (* it goes on *)
        destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection E as <- <-.
        destruct (node_up_step f IH n a (nrm1, b1, r1, f1) s t1 (ONext s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) (in_or_app _ _ _ (or_introl Hy))))
          as [Hp1 Hh1].
        cbn [post post3 olive] in Hp1.
        destruct (Nat.le_gt_cases (cev s1) N) as [Hl1 | Hd1].
        -- destruct (Hp1 Hl1) as (a1 & -> & Hs1).
           destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|] eqn:A2; [| discriminate Ha]. injection Ha as <-.
           destruct (IH r a1 (nrm2, b2, r2, f2) s1 t2 o2 A2 (fun _ => Hs1) E2
                       (fun q x np y Hq Hy => Hc q x np y (pcalls_rest _ _ _ Hq) (in_or_app _ _ _ (or_intror Hy))))
             as [Hp2 Hh2].
           split; [| exact (noted_upto_app t1 t2 Hh1 Hh2)].
           intro Hol. specialize (Hp2 Hol).
           cbn [post] in Hp2 |- *. destruct o2 as [s2 | l2 s2 | s2 | |]; cbn [post3] in Hp2 |- *; try exact I.
           ++ exact Hp2.
           ++ destruct Hp2 as (e & Hin & He). exists e. split; [apply in_or_app; right; exact Hin | exact He].
           ++ destruct Hp2 as (e & Hin & He). exists e. split; [apply in_or_app; right; exact Hin | exact He].
        -- (* the rest runs past the calls asked about: nothing is said of it *)
           destruct (run_calls_rise uo bo O f r s1 t2 o2 E2) as (Hr1 & _ & Hr3 & _).
           split.
           ++ intro Hol. destruct R as [[[nrm brs] rets] fs].
              destruct o2 as [s2 | l2 s2 | s2 | |]; cbn [olive] in Hol; cbn [post post3]; try exact I;
                exfalso; pose proof (Hr3 s2 eq_refl); lia.
           ++ intros p x Hin Hl. apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [exact (Hh1 p x Hin Hl) |].
              exfalso. pose proof (Hr1 p x Hin). lia.
      * (* a branch *)
        injection E as <- <-.
        destruct (node_up_step f IH n a (nrm1, b1, r1, f1) s t1 (OBr l1 s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [Hp1 Hh1].
        split; [| exact Hh1]. cbn [post post3 olive] in Hp1.
        destruct nrm1 as [a1|].
        -- destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|]; [| discriminate Ha]. injection Ha as <-.
           intro Hol. destruct (Hp1 Hol) as (e & Hin & He).
           exists e. split; [apply in_or_app; left; exact Hin | exact He].
        -- injection Ha as <-. intro Hol. destruct (Hp1 Hol) as (e & Hin & He).
           exists e. split; [exact Hin | exact He].
      * (* a return *)
        injection E as <- <-.
        destruct (node_up_step f IH n a (nrm1, b1, r1, f1) s t1 (ORet s1) A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [Hp1 Hh1].
        split; [| exact Hh1]. cbn [post post3 olive] in Hp1.
        destruct nrm1 as [a1|].
        -- destruct (seqa an1 r a1) as [[[[nrm2 b2] r2] f2]|]; [| discriminate Ha]. injection Ha as <-.
           intro Hol. destruct (Hp1 Hol) as (e & Hin & He).
           exists e. split; [apply in_or_app; left; exact Hin | exact He].
        -- injection Ha as <-. intro Hol. destruct (Hp1 Hol) as (e & Hin & He).
           exists e. split; [exact Hin | exact He].
      * injection E as <- <-.
        destruct (node_up_step f IH n a (nrm1, b1, r1, f1) s t1 OTrap A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [_ Hh1].
        split; [intros _; destruct R as [[[nrm brs] rets] fs]; exact I | exact Hh1].
      * injection E as <- <-.
        destruct (node_up_step f IH n a (nrm1, b1, r1, f1) s t1 OFuel A1 Hs E1
                    (fun q x np y Hq Hy => Hc q x np y (pcalls_first _ _ _ Hq) Hy)) as [_ Hh1].
        split; [intros _; destruct R as [[[nrm brs] rets] fs]; exact I | exact Hh1].
Qed.

End Upto.

(* The run has come to `x` (the events before it: `t1`). Only the calls the
   run met BEFORE `x` are asked about; of the call `x` may stand at, and of
   everything after, nothing is. Then a description `note` accepted where
   `x` stands holds of `x`. *)
Theorem frame_prov_upto : forall tree n R fuel s tr o t1 p x t2,
  seqa an1 tree (init n) = Some R ->
  (forall i, cloc s (Z.of_nat i) = loc0 (Z.of_nat i)) ->
  run uo bo O fuel tree s = (tr, o) ->
  tr = t1 ++ (p, x) :: t2 ->
  (forall q c np y, In (q, c, np, 1%nat) (calls tree) -> In (q, y) t1 ->
     (S (cev y) <= cev x)%nat -> call_ok c np (cstk y) (oval O (cev y) 0%nat)) ->
  exists nd a, npos nd = p /\ note nd a <> None /\ sim a x.
Proof.
  intros tree n R fuel s tr o t1 p x t2 Ha H0 E Etr Hc.
  assert (Hcu : calls_ok_upto (cev x) (calls tree) tr).
  { intros q c np y Hq Hy Hlt. apply (Hc q c np y Hq); [| exact Hlt].
    rewrite Etr in Hy. apply in_app_or in Hy. destruct Hy as [Hy | [Hy | Hy]]; [exact Hy | |].
    - injection Hy as _ <-. lia.
    - destruct (run_calls_rise uo bo O fuel tree s tr o E) as (_ & H2 & _).
      specialize (H2 t1 p x t2 Etr q y Hy). lia. }
  destruct (up_fuel (cev x) fuel tree (init n) R s tr o Ha (fun _ => init_sim n s H0) E Hcu) as [_ Hh].
  apply (Hh p x); [rewrite Etr; apply in_or_app; right; left; reflexivity | lia].
Qed.

End Prov.

Print Assumptions frame_prov.
Print Assumptions frame_prov_upto.

(* ══ WHAT `note` IS ════════════════════════════════════════════════════ *)

(* Asking nothing. *)
Definition note_none (n : node) (a : ast) : option (list fact) := Some [].

(* Asking, at byte `p`, that operand `k` from the top is one of `l`. The
   byte of an entry is a binary integer: a list of some hundred accesses is
   looked through at every instruction, and comparing unary naturals there
   took the minutes and the gigabytes. *)
Definition chk (want : list (Z * nat * list src)) (p : nat) (a : ast) : bool :=
  let pz := Z.of_nat p in
  forallb (fun w : Z * nat * list src =>
             let '(q, k, l) := w in
             negb (q =? pz)
             || ((k <? length (astk a))%nat && ale (nth k (astk a) None) (Some l))) want.

Definition note_chk (want : list (Z * nat * list src)) (n : node) (a : ast) : option (list fact) :=
  if chk want (npos n) a then Some [] else None.

Lemma note_chk_stk : forall want n ls a, note_chk want n (mkA ls (astk a)) = note_chk want n a.
Proof. reflexivity. Qed.

Lemma noted_chk : forall loc0 FR FRS want t,
  noted loc0 FR FRS (note_chk want) t ->
  forall p k l x v, In (Z.of_nat p, k, l) want -> In (p, x) t -> nth_error (cstk x) k = Some v ->
  from loc0 FR FRS l v.
Proof.
  intros loc0 FR FRS want t H p k l x v Hw Hx Hn. destruct (H p x Hx) as (n & a & Hp & Hnn & [_ Hs]).
  unfold note_chk in Hnn. destruct (chk want (npos n) a) eqn:Hc; [| exfalso; apply Hnn; reflexivity].
  unfold chk in Hc. cbv zeta in Hc. rewrite forallb_forall in Hc. specialize (Hc (Z.of_nat p, k, l) Hw).
  cbv beta iota in Hc.
  rewrite Hp, Z.eqb_refl in Hc. cbn [negb orb] in Hc. apply andb_prop in Hc. destruct Hc as [Hk Hle].
  apply Nat.ltb_lt in Hk.
  exact (ale_sound loc0 FR FRS _ (Some l) v Hle (stk_sim_nth_error loc0 FR FRS _ _ k v Hs Hk Hn)).
Qed.

(* Writing down, at a load or a store, what is known of the address.
   Proposes; nothing rests on it. *)
Definition note_col (n : node) (a : ast) : option (list fact) :=
  Some (match n with
        | NPlain p (QLoad op off) => [(p, 0%nat, nth 0 (astk a) None)]
        | NPlain p (QStore op off) => [(p, 1%nat, nth 1 (astk a) None)]
        | _ => []
        end).

(* The loads and stores of a tree: the byte, which operand is the address,
   the offset and how many bytes. *)
Fixpoint accs1 (n : node) : list (nat * nat * Z * Z) :=
  match n with
  | NPlain p (QLoad op off) => match width op with Some w => [(p, 0%nat, off, w)] | None => [] end
  | NPlain p (QStore op off) => match width op with Some w => [(p, 1%nat, off, w)] | None => [] end
  | NBlock _ _ body => flat_map accs1 body
  | NLoop _ _ body => flat_map accs1 body
  | NIf _ _ _ thn els => flat_map accs1 thn ++ flat_map accs1 els
  | _ => []
  end.

Definition accs (ns : list node) : list (nat * nat * Z * Z) := flat_map accs1 ns.

(* How far past a value of source `r` an access may reach, to be listed:
   the twelve bytes of a header, past what an allocation left or a parameter
   held; the header and the `n` bytes asked for, past what an allocation
   called with `n` below 2^31 left; and, past a constant `c`: as far as `hp`
   when `c` is 100 or more (so the bytes touched end at or below `hp`: with
   `hp` the heap's start, the access is in the static area), or as far as 48
   when `c` is 16 to 48. A constant from 49 to 99 is never listed (the free
   lists' table: thirteen words from 48), nor one below 16: the allocator's
   list of large blocks keeps its sentinel there (its size word at 4, its
   next word at 12: LargeTree.v's `LHEAD`). The low range does not depend on
   `hp`: with `hp` 0 a constant of 16 to 48 is still listed. *)
Definition reach_of (hp : Z) (r : src) : option Z :=
  match r with
  | SFresh => Some 12
  | SParam _ => Some 12
  | SSized n => if (0 <=? n) && (n <? 2147483648) then Some (12 + n) else None
  | SConst c =>
      if (100 <=? c) && (c <=? hp) then Some (hp - c)
      else if (16 <=? c) && (c <=? 48) then Some (48 - c)
      else None
  end.

Definition fits (hp off wd : Z) (r : src) : bool :=
  match reach_of hp r with
  | Some b => off + wd <=? b
  | None => false
  end.

(* A listed access is a load or a store of the tree, at that byte, with that
   operand as its address, and it reaches no further than EVERY source the
   entry names allows. *)
Definition within_in (hp : Z) (zaccs : list (Z * nat * Z * Z)) (w : Z * nat * list src) : bool :=
  existsb (fun c : Z * nat * Z * Z =>
             (fst (fst (fst c)) =? fst (fst w)) && Nat.eqb (snd (fst (fst c))) (snd (fst w))
             && (0 <=? snd (fst c)) && forallb (fits hp (snd (fst c)) (snd c)) (snd w)) zaccs.

(* The tree's accesses with the byte as a binary integer (made once). *)
Definition zaccs_of (tree : list node) : list (Z * nat * Z * Z) :=
  map (fun c : nat * nat * Z * Z => (Z.of_nat (fst (fst (fst c))), snd (fst (fst c)), snd (fst c), snd c))
      (accs tree).

Definition within_at (hp : Z) (tree : list node) (w : Z * nat * list src) : bool :=
  within_in hp (zaccs_of tree) w.

Definition within_all (hp : Z) (tree : list node) (want : list (Z * nat * list src)) : bool :=
  let za := zaccs_of tree in forallb (within_in hp za) want.

Lemma within_at_sound : forall hp tree p k l,
  within_at hp tree (Z.of_nat p, k, l) = true ->
  exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                 /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b.
Proof.
  intros hp tree p k l H. unfold within_at, within_in in H. apply existsb_exists in H.
  destruct H as ([[[qz j] off] wd] & Hin & Hc). cbn [fst snd] in Hc.
  unfold zaccs_of in Hin. apply in_map_iff in Hin. destruct Hin as ([[[q j0] off0] wd0] & He & Hin).
  cbn [fst snd] in He. injection He as <- <- <- <-.
  apply andb_prop in Hc. destruct Hc as [Hc H4]. apply andb_prop in Hc. destruct Hc as [Hc H3].
  apply andb_prop in Hc. destruct Hc as [H1 H2].
  apply Z.eqb_eq in H1. apply Nat2Z.inj in H1. apply Nat.eqb_eq in H2. apply Z.leb_le in H3. subst q j0.
  exists off0, wd0. split; [exact Hin | split; [exact H3 |]].
  intros r Hr. rewrite forallb_forall in H4. specialize (H4 r Hr). unfold fits in H4.
  destruct (reach_of hp r) as [b|]; [| discriminate H4]. exists b. split; [reflexivity | apply Z.leb_le; exact H4].
Qed.

Lemma within_all_sound : forall hp tree want,
  within_all hp tree want = true -> forall w, In w want -> within_at hp tree w = true.
Proof.
  intros hp tree want H w Hw. unfold within_all in H. cbv zeta in H. rewrite forallb_forall in H. exact (H w Hw).
Qed.

(* What `reach_of` gives a constant: the bytes touched lie from 100 up and end at
   or below `hp`, or end at or below 48. The free lists' table (thirteen words
   from 48, as in every shipped module: StructuralRuntime.v's `free_body 48`) is
   in neither, so an access a statement lists at a constant is not an access of
   that table. *)
Lemma reach_const : forall hp c b off wd,
  reach_of hp (SConst c) = Some b -> off + wd <= b -> 0 <= off ->
  0 <= c /\ ((100 <= c + off /\ c + off + wd <= hp) \/ (16 <= c + off /\ c + off + wd <= 48)).
Proof.
  intros hp c b off wd H Hle Hoff. cbn [reach_of] in H.
  destruct ((100 <=? c) && (c <=? hp)) eqn:E.
  - assert (Hb : b = hp - c) by (inversion H; reflexivity). subst b.
    apply andb_prop in E. destruct E as [E0 _]. apply Z.leb_le in E0.
    split; [lia | left; lia].
  - destruct ((16 <=? c) && (c <=? 48)) eqn:E2; [| discriminate H].
    assert (Hb : b = 48 - c) by (inversion H; reflexivity). subst b.
    apply andb_prop in E2. destruct E2 as [E0 _]. apply Z.leb_le in E0.
    split; [lia | right; lia].
Qed.

(* What it gives an allocation of the constant size `n`: `n` is below 2^31, so
   the allocator's own arithmetic on it (`(n + 15) and -4`, 32 bits) does not
   wrap. A constant that reads as 2^31 or more is taken as no size. *)
Lemma reach_sized : forall hp n b,
  reach_of hp (SSized n) = Some b -> 0 <= n < 2147483648 /\ b = 12 + n.
Proof.
  intros hp n b H. cbn [reach_of] in H.
  destruct ((0 <=? n) && (n <? 2147483648)) eqn:E; [| discriminate H].
  assert (Hb : b = 12 + n) by (inversion H; reflexivity).
  apply andb_prop in E. destruct E as [E0 E1]. apply Z.leb_le in E0. apply Z.ltb_lt in E1. split; [lia | exact Hb].
Qed.

Example a_size_that_reads_as_minus_one_is_no_size :
  reach_of 1000 (SSized 4294967295) = None /\ reach_of 1000 (SSized 16) = Some 28.
Proof. split; reflexivity. Qed.

(* 60 is a word of the free lists' table; 44 + 8 reaches into it; 44 and 100 do not. *)
Example the_free_lists_table_is_never_within_reach :
  fits 70000 0 4 (SConst 60) = false /\ fits 70000 8 4 (SConst 44) = false
  /\ fits 70000 0 4 (SConst 44) = true /\ fits 70000 0 4 (SConst 100) = true.
Proof. repeat split; reflexivity. Qed.

(* 0 with offset 12 is the next word of the sentinel of the allocator's list
   of large blocks, and 4 its size word: neither is listed, nor anything else
   below 16. *)
Example the_large_list_s_sentinel_is_never_within_reach :
  fits 70000 12 4 (SConst 0) = false /\ fits 70000 0 4 (SConst 4) = false
  /\ fits 70000 0 4 (SConst 12) = false /\ fits 70000 0 4 (SConst 16) = true.
Proof. repeat split; reflexivity. Qed.

(* ══ THROUGH THE CALLS ═════════════════════════════════════════════════ *)

Section Exec.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* The functions accounted for, and the table. *)
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* The allocator, and the summaries of the others. *)
Variable alloc : Z.
Variable sm : Z -> option (list src).
Variable K : nat.

(* `v` is what a call of the allocator left: in this function's run, or in
   the run of a function it called. *)
Fixpoint alloc_in (d : nat) (f : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) (v : Z)
  {struct d} : Prop :=
  match d with
  | O => False
  | S d' =>
      exists tree,
        trees f = Some tree
        /\ ((exists q np y,
               In (q, alloc, np, 1%nat) (calls tree) /\ In (q, y) tr /\ v = oval Or (cev y) 0%nat)
            \/ (exists q x np y O' fuel' s' tr' o' sf,
                  In (q, x, np, 1%nat) (calls tree) /\ In (q, y) tr
                  /\ exec_r uo bo trees tbl d' x O' fuel' s' tr' o'
                  /\ entered np y s' /\ outst o' sf /\ handed_back Or 1%nat y sf
                  /\ alloc_in d' x O' fuel' s' tr' o' v))
  end.

(* The same, with what was on top of the stack the allocator was called on:
   `n` (the allocator takes one operand: the size asked for). *)
Fixpoint alloc_in_sz (d : nat) (f : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) (n v : Z)
  {struct d} : Prop :=
  match d with
  | O => False
  | S d' =>
      exists tree,
        trees f = Some tree
        /\ ((exists q np y rest,
               In (q, alloc, np, 1%nat) (calls tree) /\ In (q, y) tr /\ v = oval Or (cev y) 0%nat
               /\ cstk y = n :: rest)
            \/ (exists q x np y O' fuel' s' tr' o' sf,
                  In (q, x, np, 1%nat) (calls tree) /\ In (q, y) tr
                  /\ exec_r uo bo trees tbl d' x O' fuel' s' tr' o'
                  /\ entered np y s' /\ outst o' sf /\ handed_back Or 1%nat y sf
                  /\ alloc_in_sz d' x O' fuel' s' tr' o' n v))
  end.

(* What was left by a call with `n` on top was left by a call. *)
Lemma alloc_in_sz_in : forall d f Or fuel s tr o n v,
  alloc_in_sz d f Or fuel s tr o n v -> alloc_in d f Or fuel s tr o v.
Proof.
  induction d as [|d IH]; intros f Or fuel s tr o n v H; [destruct H |].
  cbn [alloc_in_sz] in H. cbn [alloc_in]. destruct H as (tree & Ht & [H | H]); exists tree; (split; [exact Ht |]).
  - left. destruct H as (q & np & y & rest & Hq & Hy & Hv & _). exists q, np, y.
    split; [exact Hq | split; [exact Hy | exact Hv]].
  - right. destruct H as (q & x & np & y & O' & fuel' & s' & tr' & o' & sf & Hq & Hy & E & He & Ho & Hb & H).
    exists q, x, np, y, O', fuel', s', tr', o', sf.
    split; [exact Hq |]. split; [exact Hy |]. split; [exact E |]. split; [exact He |].
    split; [exact Ho |]. split; [exact Hb | exact (IH x O' fuel' s' tr' o' n v H)].
Qed.

(* Every summary is checked on its own function's tree, under the
   summaries. *)
Hypothesis Hsm : forall x l, sm x = Some l -> x <> alloc ->
  0 <= x
  /\ exists tree n R,
       trees x = Some tree
       /\ seqa (an1 alloc sm K note_none) tree (init n) = Some R
       /\ exit_ok l R = true.

Theorem prov_exec : forall d f Or fuel s tr o,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  forall (note : node -> ast -> option (list fact)),
    (forall n ls a, note n (mkA ls (astk a)) = note n a) ->
    forall tree n R,
      trees f = Some tree ->
      seqa (an1 alloc sm K note) tree (init n) = Some R ->
      noted (cloc s) (alloc_in d f Or fuel s tr o) (alloc_in_sz d f Or fuel s tr o) note tr
      /\ forall l sf v rest, outst o sf -> exit_ok l R = true -> cstk sf = v :: rest ->
           from (cloc s) (alloc_in d f Or fuel s tr o) (alloc_in_sz d f Or fuel s tr o) l v.
Proof.
  induction d as [|d IH]; intros f Or fuel s tr o E note Hnote tree n R Ht Ha; [destruct E |].
  pose proof E as E0. cbn [exec_r] in E. destruct E as (tree' & Ht' & Er & Hc).
  rewrite Ht in Ht'. injection Ht' as <-.
  apply (frame_prov (cloc s) (alloc_in (S d) f Or fuel s tr o) (alloc_in_sz (S d) f Or fuel s tr o)
           uo bo Or alloc sm K note Hnote tree n R fuel s tr o Ha (fun i => eq_refl) Er).
  intros q x np y Hq Hy. unfold call_ok.
  destruct (x =? alloc) eqn:Ex.
  - apply Z.eqb_eq in Ex. subst x. split.
    + cbn [alloc_in]. exists tree. split; [exact Ht |]. left. exists q, np, y.
      split; [exact Hq | split; [exact Hy | reflexivity]].
    + intros n0 rest Hstk. cbn [alloc_in_sz]. exists tree. split; [exact Ht |]. left. exists q, np, y, rest.
      split; [exact Hq | split; [exact Hy | split; [reflexivity | exact Hstk]]].
  - destruct (sm x) as [l|] eqn:Es; [| exact I].
    apply Z.eqb_neq in Ex. destruct (Hsm x l Es Ex) as (Hx0 & treex & nx & Rx & Htx & Hax & Hex).
    destruct (Hc q x np 1%nat y Hq Hy) as [Hnp [Hsub | [Hind | Himp]]].
    + destruct Hsub as (_ & O' & fuel' & s' & tr' & o' & sf & E' & Hent & Hout & Hback).
      destruct (IH x O' fuel' s' tr' o' E' note_none (fun _ _ _ => eq_refl) treex nx Rx Htx Hax) as [_ Hret].
      pose proof Hback as (_ & _ & Hres). destruct (Hres eq_refl) as [rest Hk].
      destruct (Hret l sf _ rest Hout Hex Hk) as (r & Hr & Hv).
      exists r. split; [exact Hr |]. destruct r as [|j|c|n0]; cbn [is_src] in Hv; cbn [src_ok].
      * cbn [alloc_in]. exists tree. split; [exact Ht |]. right.
        exists q, x, np, y, O', fuel', s', tr', o', sf.
        split; [exact Hq |]. split; [exact Hy |]. split; [exact E' |]. split; [exact Hent |].
        split; [exact Hout |]. split; [exact Hback | exact Hv].
      * intro Hj. rewrite Hv. destruct Hent as (_ & _ & Hpar). exact (Hpar j Hj).
      * exact Hv.
      * cbn [alloc_in_sz]. exists tree. split; [exact Ht |]. right.
        exists q, x, np, y, O', fuel', s', tr', o', sf.
        split; [exact Hq |]. split; [exact Hy |]. split; [exact E' |]. split; [exact Hent |].
        split; [exact Hout |]. split; [exact Hback | exact Hv].
    + destruct Hind as [Hneg _]. lia.
    + destruct Himp as (_ & Hnone & _). rewrite Htx in Hnone. discriminate Hnone.
Qed.

(* ── up to a state ──

   `exec_r` is of a function's whole run, and of calls that all returned.
   Here the run of `f` has COME TO a state `x` (the events before it: `t1`),
   and only the calls it met before `x` that had been answered by then are
   accounted for, each by an execution of the callee that ended. Nothing is
   asked of the call the run may stand at in `x` (it may never return: a
   trap, an exit), nor of anything after it. *)
Definition exec_r_upto (d : nat) (f : Z) (Or : orc) (fuel : nat) (s : cst) (t1 : trace) (p : nat) (x : cst)
  : Prop :=
  exists tree tr o t2,
    trees f = Some tree
    /\ run uo bo Or fuel tree s = (tr, o)
    /\ tr = t1 ++ (p, x) :: t2
    /\ forall q c np nr y, In (q, c, np, nr) (calls tree) -> In (q, y) t1 -> (S (cev y) <= cev x)%nat ->
         (np <= length (cstk y))%nat
         /\ ((0 <= c
              /\ exists O' fuel' s' tr' o' sf,
                   exec_r uo bo trees tbl d c O' fuel' s' tr' o'
                   /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
             \/ (c < 0
                 /\ exists t O' fuel' s' tr' o' sf,
                      In t tbl /\ exec_r uo bo trees tbl d t O' fuel' s' tr' o'
                      /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                      /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
             \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y)).

(* Every state of a whole execution is one it has come to. *)
Lemma exec_r_is_upto : forall d f Or fuel s tr o t1 p x t2,
  exec_r uo bo trees tbl (S d) f Or fuel s tr o -> tr = t1 ++ (p, x) :: t2 ->
  exec_r_upto d f Or fuel s t1 p x.
Proof.
  intros d f Or fuel s tr o t1 p x t2 H Etr. cbn [exec_r] in H. destruct H as (tree & Ht & Er & Hc).
  exists tree, tr, o, t2. split; [exact Ht |]. split; [exact Er |]. split; [exact Etr |].
  intros q c np nr y Hq Hy _. apply (Hc q c np nr y Hq). rewrite Etr. apply in_or_app. left. exact Hy.
Qed.

(* What a call of the allocator left BEFORE the run came to `x`: a call among
   the events before `x`, answered by then; or a call in the run of a
   function called there, which had returned by then. *)
Definition alloc_before (d : nat) (tree : list node) (Or : orc) (t1 : trace) (x : cst) (v : Z) : Prop :=
  (exists q np y,
     In (q, alloc, np, 1%nat) (calls tree) /\ In (q, y) t1 /\ (S (cev y) <= cev x)%nat
     /\ v = oval Or (cev y) 0%nat)
  \/ (exists q c np y O' fuel' s' tr' o' sf,
        In (q, c, np, 1%nat) (calls tree) /\ In (q, y) t1 /\ (S (cev y) <= cev x)%nat
        /\ exec_r uo bo trees tbl d c O' fuel' s' tr' o'
        /\ entered np y s' /\ outst o' sf /\ handed_back Or 1%nat y sf
        /\ alloc_in d c O' fuel' s' tr' o' v).

(* The same, with the size the allocator was asked for. *)
Definition alloc_before_sz (d : nat) (tree : list node) (Or : orc) (t1 : trace) (x : cst) (n v : Z) : Prop :=
  (exists q np y rest,
     In (q, alloc, np, 1%nat) (calls tree) /\ In (q, y) t1 /\ (S (cev y) <= cev x)%nat
     /\ v = oval Or (cev y) 0%nat /\ cstk y = n :: rest)
  \/ (exists q c np y O' fuel' s' tr' o' sf,
        In (q, c, np, 1%nat) (calls tree) /\ In (q, y) t1 /\ (S (cev y) <= cev x)%nat
        /\ exec_r uo bo trees tbl d c O' fuel' s' tr' o'
        /\ entered np y s' /\ outst o' sf /\ handed_back Or 1%nat y sf
        /\ alloc_in_sz d c O' fuel' s' tr' o' n v).

Lemma alloc_before_sz_in : forall d tree Or t1 x n v,
  alloc_before_sz d tree Or t1 x n v -> alloc_before d tree Or t1 x v.
Proof.
  intros d tree Or t1 x n v [H | H].
  - left. destruct H as (q & np & y & rest & Hq & Hy & Hlt & Hv & _). exists q, np, y.
    split; [exact Hq | split; [exact Hy | split; [exact Hlt | exact Hv]]].
  - right. destruct H as (q & c & np & y & O' & fuel' & s' & tr' & o' & sf & Hq & Hy & Hlt & E & He & Ho & Hb & H).
    exists q, c, np, y, O', fuel', s', tr', o', sf.
    split; [exact Hq |]. split; [exact Hy |]. split; [exact Hlt |]. split; [exact E |]. split; [exact He |].
    split; [exact Ho |]. split; [exact Hb | exact (alloc_in_sz_in d c O' fuel' s' tr' o' n v H)].
Qed.

(* What was left before a state of a whole execution was left in that
   execution: the statement up to a state says no less of a whole execution
   than `prov_exec` does. *)
Lemma alloc_before_in : forall d f Or fuel s tr o tree t1 p x t2 v,
  trees f = Some tree -> tr = t1 ++ (p, x) :: t2 ->
  alloc_before d tree Or t1 x v -> alloc_in (S d) f Or fuel s tr o v.
Proof.
  intros d f Or fuel s tr o tree t1 p x t2 v Ht Etr H. cbn [alloc_in]. exists tree. split; [exact Ht |].
  assert (Hin : forall q y, In (q, y) t1 -> In (q, y) tr).
  { intros q y Hy. rewrite Etr. apply in_or_app. left. exact Hy. }
  destruct H as [H | H].
  - left. destruct H as (q & np & y & Hq & Hy & _ & Hv). exists q, np, y.
    split; [exact Hq | split; [exact (Hin q y Hy) | exact Hv]].
  - right. destruct H as (q & c & np & y & O' & fuel' & s' & tr' & o' & sf & Hq & Hy & _ & E & He & Ho & Hb & H).
    exists q, c, np, y, O', fuel', s', tr', o', sf.
    split; [exact Hq |]. split; [exact (Hin q y Hy) |]. split; [exact E |]. split; [exact He |].
    split; [exact Ho |]. split; [exact Hb | exact H].
Qed.

(* In a run that has come to `x`, a description accepted where `x` stands
   holds of `x`, `SFresh` and `SSized n` standing for what a call of the
   allocator left before the run came to `x`. *)
Theorem prov_upto : forall d f Or fuel s t1 p x,
  exec_r_upto d f Or fuel s t1 p x ->
  forall (note : node -> ast -> option (list fact)),
    (forall n ls a, note n (mkA ls (astk a)) = note n a) ->
    forall tree n R,
      trees f = Some tree ->
      seqa (an1 alloc sm K note) tree (init n) = Some R ->
      exists nd a, npos nd = p /\ note nd a <> None
        /\ sim (cloc s) (alloc_before d tree Or t1 x) (alloc_before_sz d tree Or t1 x) a x.
Proof.
  intros d f Or fuel s t1 p x (tree' & tr & o & t2 & Ht' & Er & Etr & Hc) note Hnote tree n R Ht Ha.
  rewrite Ht in Ht'. injection Ht' as <-.
  apply (frame_prov_upto (cloc s) (alloc_before d tree Or t1 x) (alloc_before_sz d tree Or t1 x)
           uo bo Or alloc sm K note Hnote tree n R fuel s tr o t1 p x t2 Ha (fun i => eq_refl) Er Etr).
  intros q c np y Hq Hy Hlt. unfold call_ok.
  destruct (c =? alloc) eqn:Ex.
  - apply Z.eqb_eq in Ex. subst c. split.
    + left. exists q, np, y. split; [exact Hq | split; [exact Hy | split; [exact Hlt | reflexivity]]].
    + intros n0 rest Hstk. left. exists q, np, y, rest.
      split; [exact Hq | split; [exact Hy | split; [exact Hlt | split; [reflexivity | exact Hstk]]]].
  - destruct (sm c) as [l|] eqn:Es; [| exact I].
    apply Z.eqb_neq in Ex. destruct (Hsm c l Es Ex) as (Hx0 & treex & nx & Rx & Htx & Hax & Hex).
    destruct (Hc q c np 1%nat y Hq Hy Hlt) as [Hnp [Hsub | [Hind | Himp]]].
    + destruct Hsub as (_ & O' & fuel' & s' & tr' & o' & sf & E' & Hent & Hout & Hback).
      destruct (prov_exec d c O' fuel' s' tr' o' E' note_none (fun _ _ _ => eq_refl) treex nx Rx Htx Hax)
        as [_ Hret].
      pose proof Hback as (_ & _ & Hres). destruct (Hres eq_refl) as [rest Hk].
      destruct (Hret l sf _ rest Hout Hex Hk) as (r & Hr & Hv).
      exists r. split; [exact Hr |]. destruct r as [|j|c0|n0]; cbn [is_src] in Hv; cbn [src_ok].
      * right. exists q, c, np, y, O', fuel', s', tr', o', sf.
        split; [exact Hq |]. split; [exact Hy |]. split; [exact Hlt |]. split; [exact E' |].
        split; [exact Hent |]. split; [exact Hout |]. split; [exact Hback | exact Hv].
      * intro Hj. rewrite Hv. destruct Hent as (_ & _ & Hpar). exact (Hpar j Hj).
      * exact Hv.
      * right. exists q, c, np, y, O', fuel', s', tr', o', sf.
        split; [exact Hq |]. split; [exact Hy |]. split; [exact Hlt |]. split; [exact E' |].
        split; [exact Hent |]. split; [exact Hout |]. split; [exact Hback | exact Hv].
    + destruct Hind as [Hneg _]. lia.
    + destruct Himp as (_ & Hnone & _). rewrite Htx in Hnone. discriminate Hnone.
Qed.

End Exec.

Print Assumptions prov_exec.
Print Assumptions prov_upto.

(* ══ ON THE BODIES OF A MODULE ═════════════════════════════════════════ *)

(* The function, how many of its locals the entry names, its summary. *)
Definition entry : Type := (Z * nat * list src)%type.

Fixpoint sm_of (Sm : list entry) (x : Z) : option (list src) :=
  match Sm with
  | [] => None
  | e :: r => if fst (fst e) =? x then Some (snd e) else sm_of r x
  end.

Lemma sm_of_in : forall Sm x l, sm_of Sm x = Some l -> exists n, In (x, n, l) Sm.
Proof.
  induction Sm as [|[[y n0] l0] r IH]; intros x l H; [discriminate H |].
  cbn [sm_of fst snd] in H. destruct (y =? x) eqn:E.
  - apply Z.eqb_eq in E. subst y. injection H as <-. exists n0. left. reflexivity.
  - destruct (IH x l H) as (n & Hin). exists n. right. exact Hin.
Qed.

Section Bodies.

Variable types imps funcs : list Z.
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable tbl : list Z.
Variable alloc : Z.
Variable K : nat.
Variable fns : list (Z * list Z).

Definition sum_ok1 (Sm : list entry) (e : entry) : bool :=
  (0 <=? fst (fst e))
  && match tree_at types imps funcs fns (fst (fst e)) with
     | Some t =>
         match seqa (an1 alloc (sm_of Sm) K note_none) t (init (snd (fst e))) with
         | Some R => exit_ok (snd e) R
         | None => false
         end
     | None => false
     end.

Definition sums_ok (Sm : list entry) : bool := forallb (sum_ok1 Sm) Sm.

Lemma sums_ok_sound : forall Sm,
  sums_ok Sm = true ->
  forall x l, sm_of Sm x = Some l -> x <> alloc ->
  0 <= x
  /\ exists tree n R,
       tree_at types imps funcs fns x = Some tree
       /\ seqa (an1 alloc (sm_of Sm) K note_none) tree (init n) = Some R
       /\ exit_ok l R = true.
Proof.
  intros Sm H x l Hs _. destruct (sm_of_in Sm x l Hs) as (n & Hin).
  unfold sums_ok in H. rewrite forallb_forall in H. specialize (H _ Hin).
  unfold sum_ok1 in H. cbn [fst snd] in H.
  apply andb_prop in H. destruct H as [H0 H]. apply Z.leb_le in H0. split; [exact H0 |].
  destruct (tree_at types imps funcs fns x) as [t|]; [| discriminate H].
  destruct (seqa (an1 alloc (sm_of Sm) K note_none) t (init n)) as [R|] eqn:ER; [| discriminate H].
  exists t, n, R. split; [reflexivity |]. split; [exact ER | exact H].
Qed.

Definition prov_ok (hp : Z) (Sm : list entry) (f : Z) (n : nat) (want : list (Z * nat * list src)) : bool :=
  match tree_at types imps funcs fns f with
  | Some t =>
      within_all hp t want
      && match seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n) with
         | Some _ => true
         | None => false
         end
  | None => false
  end.

(* At every listed byte of a listed function: a load or a store starts
   there, of bytes `off` to `off + wd` past its address, and every source
   `r` the entry names allows that far (`reach_of`: twelve bytes past what a
   parameter held or an allocation left; twelve and `n` past what an
   allocation called with `n` left). And in every execution through the
   calls, every time the run stands at that byte, the address is one of the
   named sources: what that local held when the function was entered, what
   a call of the allocator left in this execution, or what a call of the
   allocator with `n` on top of its stack left in this execution. (That no
   other instruction starts at the byte is not asked here: the conclusion
   is about every time the run stands at it.) *)
Theorem prov_frame_exec : forall hp Sm f n want,
  sums_ok Sm = true ->
  prov_ok hp Sm f n want = true ->
  exists tree,
    tree_at types imps funcs fns f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) want ->
       (exists off wd, In (p, k, off, wd) (accs tree) /\ 0 <= off
                       /\ forall r, In r l -> exists b, reach_of hp r = Some b /\ off + wd <= b)
       /\ forall d Or fuel s tr o,
            exec_r uo bo (tree_at types imps funcs fns) tbl d f Or fuel s tr o ->
            forall x v, In (p, x) tr -> nth_error (cstk x) k = Some v ->
            from (cloc s)
                 (alloc_in uo bo (tree_at types imps funcs fns) tbl alloc d f Or fuel s tr o)
                 (alloc_in_sz uo bo (tree_at types imps funcs fns) tbl alloc d f Or fuel s tr o) l v.
Proof.
  intros hp Sm f n want Hs Hp. unfold prov_ok in Hp.
  destruct (tree_at types imps funcs fns f) as [t|] eqn:Et; [| discriminate Hp].
  apply andb_prop in Hp. destruct Hp as [Hh Ha].
  destruct (seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n)) as [R|] eqn:ER; [| discriminate Ha].
  exists t. split; [reflexivity |].
  intros p k l Hw. split.
  - exact (within_at_sound hp t p k l (within_all_sound hp t want Hh _ Hw)).
  - intros d Or fuel s tr o E x v Hx Hn.
    destruct (prov_exec uo bo (tree_at types imps funcs fns) tbl alloc (sm_of Sm) K (sums_ok_sound Sm Hs)
                d f Or fuel s tr o E (note_chk want) (note_chk_stk want) t n R Et ER) as [Hnoted _].
    exact (noted_chk _ _ _ want tr Hnoted p k l x v Hw Hx Hn).
Qed.

(* The same of a run that has COME TO a state `x` standing at a listed byte:
   only the calls the run met before `x` are asked about (the call `x` may
   stand at, and every later one, may never return), and what the allocator
   left was left BEFORE the run came to `x`. *)
Theorem prov_frame_upto : forall hp Sm f n want,
  sums_ok Sm = true ->
  prov_ok hp Sm f n want = true ->
  exists tree,
    tree_at types imps funcs fns f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) want ->
       forall d Or fuel s t1 x,
         exec_r_upto uo bo (tree_at types imps funcs fns) tbl d f Or fuel s t1 p x ->
         forall v, nth_error (cstk x) k = Some v ->
         from (cloc s)
              (alloc_before uo bo (tree_at types imps funcs fns) tbl alloc d tree Or t1 x)
              (alloc_before_sz uo bo (tree_at types imps funcs fns) tbl alloc d tree Or t1 x) l v.
Proof.
  intros hp Sm f n want Hs Hp. unfold prov_ok in Hp.
  destruct (tree_at types imps funcs fns f) as [t|] eqn:Et; [| discriminate Hp].
  apply andb_prop in Hp. destruct Hp as [_ Ha].
  destruct (seqa (an1 alloc (sm_of Sm) K (note_chk want)) t (init n)) as [R|] eqn:ER; [| discriminate Ha].
  exists t. split; [reflexivity |].
  intros p k l Hw d Or fuel s t1 x E v Hn.
  destruct (prov_upto uo bo (tree_at types imps funcs fns) tbl alloc (sm_of Sm) K (sums_ok_sound Sm Hs)
              d f Or fuel s t1 p x E (note_chk want) (note_chk_stk want) t n R Et ER)
    as (nd & a & Hp & Hnn & Hsim).
  apply (noted_chk _ _ _ want [(p, x)]) with (p := p) (k := k) (x := x);
    [| exact Hw | left; reflexivity | exact Hn].
  intros p' x' [Hx | []]. injection Hx as <- <-.
  exists nd, a. split; [exact Hp | split; [exact Hnn | exact Hsim]].
Qed.

End Bodies.

Print Assumptions prov_frame_exec.
Print Assumptions prov_frame_upto.

(* ══ WHAT TO STATE (proposals: nothing is proved of these) ═════════════ *)

Definition top_join (R : ares) : aval :=
  fold_right (fun e acc => ajoin (top_of e) acc) (Some []) (exits R).

(* A function, how many of its locals are parameters, its tree. *)
Definition tent : Type := (Z * nat * list node)%type.

Fixpoint somes {A : Type} (l : list (option A)) : list A :=
  match l with
  | [] => []
  | Some a :: r => a :: somes r
  | None :: r => somes r
  end.

Definition trees_of (types imps funcs : list Z) (fns : list (Z * list Z)) (L : list (Z * nat)) : list tent :=
  somes (map (fun xn : Z * nat =>
                match tree_at types imps funcs fns (fst xn) with
                | Some t => Some (fst xn, snd xn, t)
                | None => None
                end) L).

(* One function's summary again, under the summaries so far; a function
   whose results are not all known drops out. *)
Definition resum (alloc : Z) (K : nat) (Sm : list entry) (t : tent) : option entry :=
  match sm_of Sm (fst (fst t)) with
  | Some _ =>
      match seqa (an1 alloc (sm_of Sm) K note_none) (snd t) (init (snd (fst t))) with
      | Some R =>
          match top_join R with
          | Some l => Some (fst (fst t), snd (fst t), l)
          | None => None
          end
      | None => None
      end
  | None => None
  end.

Definition round (alloc : Z) (K : nat) (T : list tent) (Sm : list entry) : list entry :=
  somes (map (resum alloc K Sm) T).

Fixpoint rounds (k : nat) (alloc : Z) (K : nat) (T : list tent) (Sm : list entry) : list entry :=
  match k with
  | O => Sm
  | S k' => rounds k' alloc K T (round alloc K T Sm)
  end.

Definition sum_ok_t (alloc : Z) (K : nat) (T : list tent) (Sm : list entry) (e : entry) : bool :=
  existsb (fun t : tent =>
             (fst (fst t) =? fst (fst e))
             && match seqa (an1 alloc (sm_of Sm) K note_none) (snd t) (init (snd (fst e))) with
                | Some R => exit_ok (snd e) R
                | None => false
                end) T.

(* Summaries that are not within what their own function's tree gives are
   dropped, until none is; nothing is left when the bound is spent. *)
Fixpoint prune (k : nat) (alloc : Z) (K : nat) (T : list tent) (Sm : list entry) : list entry :=
  match k with
  | O => []
  | S k' =>
      if forallb (sum_ok_t alloc K T Sm) Sm then Sm
      else prune k' alloc K T (filter (sum_ok_t alloc K T Sm) Sm)
  end.

Definition propose (alloc : Z) (K : nat) (T : list tent) (r p : nat) : list entry :=
  prune p alloc K T
        (rounds r alloc K T (map (fun t : tent => (fst (fst t), snd (fst t), @nil src)) T)).

Fixpoint wants_of (fs : list fact) : list (Z * nat * list src) :=
  match fs with
  | [] => []
  | (p, k, Some l) :: r => (Z.of_nat p, k, l) :: wants_of r
  | (_, _, None) :: r => wants_of r
  end.

(* Every load and store whose address is one of several sources, and that
   reaches no further than each of them allows (`within_at`). *)
Definition collect (alloc : Z) (K : nat) (hp : Z) (Sm : list entry) (tree : list node) (n : nat)
  : list (Z * nat * list src) :=
  match seqa (an1 alloc (sm_of Sm) K note_col) tree (init n) with
  | Some (_, _, _, fs) => let za := zaccs_of tree in filter (within_in hp za) (wants_of fs)
  | None => []
  end.

(* ══ SMALL TREES ═══════════════════════════════════════════════════════ *)

(* The allocator is function 1. Function 7 hands back a block it allocated
   or its first operand (a routine that grows a block). *)
Definition ex_sm : list entry := [(7, 1%nat, [SFresh; SParam 0])].

Definition ex_runs (want : list (Z * nat * list src)) (tree : list node) (n : nat) : bool :=
  match seqa (an1 1 (sm_of ex_sm) 3 (note_chk want)) tree (init n) with
  | Some _ => true
  | None => false
  end.

(* local 1 := alloc(16); if local 0 then local 1 := f7(local 1); load 4(local 1) *)
Definition ex_join : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 6 (QGet 0);
   NIf 8 false false [NPlain 10 (QGet 1); NCall 12 7 1 1; NPlain 14 (QSet 1)] [];
   NPlain 17 (QGet 1); NPlain 19 (QLoad 40 4)].

Example ex_join_collect :
  collect 1 3 0 ex_sm ex_join 1 = [(19, 0%nat,[SFresh; SSized 16])].
Proof. vm_compute. reflexivity. Qed.

Example ex_join_ok : ex_runs [(19, 0%nat,[SFresh; SSized 16])] ex_join 1 = true.
Proof. vm_compute. reflexivity. Qed.

(* Only the allocation of 16 claimed: f7 may have handed back another block. *)
Example ex_join_sized_refused : ex_runs [(19, 0%nat,[SSized 16])] ex_join 1 = false.
Proof. vm_compute. reflexivity. Qed.

(* local 1 := alloc(16); store at 12 (4 bytes), load at 20 (8 bytes): both
   inside the header and the 16 bytes asked for. A load at 24 (8 bytes)
   reaches past them and is not listed. *)
Definition ex_sized : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 6 (QGet 1); NPlain 8 (QConst 0); NPlain 10 (QStore 54 12);
   NPlain 13 (QGet 1); NPlain 15 (QLoad 41 20); NPlain 18 (QDrop);
   NPlain 19 (QGet 1); NPlain 21 (QLoad 41 24)].

Example ex_sized_collect :
  collect 1 3 0 ex_sm ex_sized 1 = [(10, 1%nat, [SSized 16]); (15, 0%nat, [SSized 16])].
Proof. vm_compute. reflexivity. Qed.

Example ex_sized_beyond_not_within : within_at 0 ex_sized (21, 0%nat, [SSized 16]) = false.
Proof. vm_compute. reflexivity. Qed.

(* if local 0 then local 1 := alloc(16) else local 1 := 200 (a constant
   address); load at 12 (4 bytes). With the heap's start at 1000 the access
   is listed: inside the 16 bytes asked for, or ending at 216, below 1000.
   With the start at 210 it is not (216 is past it), nor with no start given. *)
Definition ex_static : list node :=
  [NPlain 0 (QGet 0);
   NIf 2 false false [NPlain 4 (QConst 16); NCall 6 1 1 1; NPlain 8 (QSet 1)]
                     [NPlain 10 (QConst 200); NPlain 13 (QSet 1)];
   NPlain 17 (QGet 1); NPlain 19 (QLoad 40 12)].

Example ex_static_collect :
  collect 1 3 1000 ex_sm ex_static 1 = [(19, 0%nat, [SSized 16; SConst 200])].
Proof. vm_compute. reflexivity. Qed.

Example ex_static_past_the_start : collect 1 3 210 ex_sm ex_static 1 = [].
Proof. vm_compute. reflexivity. Qed.

Example ex_static_no_start : collect 1 3 0 ex_sm ex_static 1 = [].
Proof. vm_compute. reflexivity. Qed.

(* if local 0 then local 1 := alloc(16) else local 1 := alloc(12); the tag
   word at 12 (4 bytes) is inside both; a field at 20 (8 bytes) is inside
   the first only, and is not listed. *)
Definition ex_two_sizes : list node :=
  [NPlain 0 (QGet 0);
   NIf 2 false false [NPlain 4 (QConst 16); NCall 6 1 1 1; NPlain 8 (QSet 1)]
                     [NPlain 10 (QConst 12); NCall 12 1 1 1; NPlain 14 (QSet 1)];
   NPlain 17 (QGet 1); NPlain 19 (QLoad 40 12); NPlain 22 (QDrop);
   NPlain 23 (QGet 1); NPlain 25 (QLoad 41 20)].

Example ex_two_sizes_collect :
  collect 1 3 0 ex_sm ex_two_sizes 1 = [(19, 0%nat,[SSized 16; SSized 12])].
Proof. vm_compute. reflexivity. Qed.

(* The same access claimed a parameter's: refused. *)
Example ex_join_param_refused : ex_runs [(19, 0%nat,[SParam 0])] ex_join 1 = false.
Proof. vm_compute. reflexivity. Qed.

(* local 1 := local 0; loop { local 1 := f7(local 1); br_if 0 }; load 4(local 1):
   the parameter's block, or one an allocation left. *)
Definition ex_loop : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QSet 1);
   NLoop 4 false [NPlain 6 (QGet 1); NCall 8 7 1 1; NPlain 10 (QSet 1); NPlain 12 (QGet 0); NBrIf 14 0];
   NPlain 17 (QGet 1); NPlain 19 (QLoad 40 4)].

Example ex_loop_collect :
  collect 1 3 0 ex_sm ex_loop 1 = [(19, 0%nat,[SFresh; SParam 0])].
Proof. vm_compute. reflexivity. Qed.

Example ex_loop_ok : ex_runs [(19, 0%nat,[SParam 0; SFresh])] ex_loop 1 = true.
Proof. vm_compute. reflexivity. Qed.

(* Only the parameter claimed: the branch back brings what f7 left. *)
Example ex_loop_param_refused : ex_runs [(19, 0%nat,[SParam 0])] ex_loop 1 = false.
Proof. vm_compute. reflexivity. Qed.

(* A call of a function with no summary leaves a value nobody knows. *)
Definition ex_unknown : list node :=
  [NPlain 0 (QGet 0); NCall 2 9 1 1; NPlain 4 (QSet 1); NPlain 6 (QGet 1); NPlain 8 (QLoad 40 4)].

Example ex_unknown_refused : ex_runs [(8, 0%nat, [SFresh; SParam 0])] ex_unknown 1 = false.
Proof. vm_compute. reflexivity. Qed.

Example ex_unknown_collect : collect 1 3 0 ex_sm ex_unknown 1 = [].
Proof. vm_compute. reflexivity. Qed.

(* Function 7's own tree, a block grown: `if local 1 then return local 0;
   alloc(local 1)`. Its summary is within what the tree gives, and a
   narrower one is not. *)
Definition ex_f7 : list node :=
  [NPlain 0 (QGet 1);
   NIf 2 false false [NPlain 4 (QGet 0); NReturn 6] [];
   NPlain 8 (QGet 1); NCall 10 1 1 1].

Example ex_f7_summary :
  match seqa (an1 1 (sm_of ex_sm) 3 note_none) ex_f7 (init 2) with
  | Some R => exit_ok [SFresh; SParam 0] R && negb (exit_ok [SFresh] R) && negb (exit_ok [SParam 0] R)
  | None => false
  end = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_f7_proposed :
  propose 1 3 [(7, 2%nat, ex_f7)] 4 4 = [(7, 2%nat, [SFresh; SParam 0])].
Proof. vm_compute. reflexivity. Qed.
