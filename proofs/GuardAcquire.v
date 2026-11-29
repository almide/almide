(* Almide trust spine — a recorded acquire and the instruction that performs
   it, read from the SHIPPED BYTES and judged in the kernel.

   The ownership witness records, per frame, the shares the frame takes: an
   event `a<local>` says one more share was taken on the value that local
   holds. The proven checker judges those events; nothing proven says the
   shipped function performs them. The defects of this kind that reached
   releases were exactly that gap: the event was recorded and the call of
   the rc_inc routine was not emitted.

   This file states the smallest thing that closes it for one kind of event.
   For a frame, a list of ACQUIRES (the holders its named `a` events name)
   and, for each, a WINDOW: a run of the function body's bytes that ends in
   a call of the rc_inc routine. `acquire_ok` holds when

     - every window is a path (GuardPath.v's `pdeco`: ONE way to its last
       instruction, since it may leave the block it starts in) that starts at
       an instruction of the body and ends in a call of the rc_inc routine;
     - run over expressions, the path leaves as the call's operand the very
       expression its acquire's holder stands for: the value the local
       holds at the call (`HLocal`), ONE named 32-bit word of the block that
       local holds, read from the memory the call finds (`HCell`: a cell's
       occupant, an element, a field), or a global as the call finds it
       (`HGlobal`);
     - with the record's names (`acquire_named`): certificate number i is
       acquire number i's, and its holder is one that acquire's name stands
       for (`aname`: a plain name is its local or a payload word of that
       local's block, never a header word; a cell's pseudo local is the
       cell's first payload word);
     - no two acquires share a call, unless the frame's record holds the two
       as one alternative (one share on this arm, one on the other: never
       both in one run) AND their windows come out of the two arms of one
       `if`, so that one call after the arms meet serves both
       (`acquire_alt`, given the alternatives as pairs; `acquire_ok` is
       `acquire_alt` with none).

   `node_sound`: in EVERY run of a window's decoded instructions that
   reaches the call (any locals, globals, memories, any stack beneath), the
   operand the call is handed is that value. `acquire_alt_sound` adds what
   `shares_ok` computed: the calls are distinct instructions of the body,
   one per acquire, or two listed acquires stand in the two arms of one
   `if`.

   What this does NOT say, and so is not claimed: that the call runs on
   exactly the paths on which the recorder logged the event (no semantics
   of the function's control flow is given here), nor anything about
   releases, moves or rebinds. It says each recorded acquire has its own
   instruction in the bytes that ship.

   Not here, and so trusted: that `body` is the bytes of the frame's
   function, that `inc` is the rc_inc routine's index (the anchor file's
   `rcfns`), that the acquires listed are the frame's named `a` events and
   that the pairs listed as alternatives are events the record holds in two
   arms of one alternative (the anchor file's `rc` line; the script reads
   all of it), and GuardPath.v's own list for a path. *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath.
Import ListNotations.
Open Scope Z_scope.

(* ── expressions can be compared ── *)

Definition uop_eq_dec : forall a b : uop, {a = b} + {a <> b}.
Proof. decide equality; apply Z.eq_dec. Defined.

Definition bop_eq_dec : forall a b : bop, {a = b} + {a <> b}.
Proof. decide equality; apply Z.eq_dec. Defined.

Definition ptm_eq_dec : forall a b : ptm, {a = b} + {a <> b}.
Proof.
  decide equality;
    first [ apply Z.eq_dec | apply Nat.eq_dec | apply uop_eq_dec | apply bop_eq_dec ].
Defined.

Definition ptm_eqb (a b : ptm) : bool := if ptm_eq_dec a b then true else false.

Lemma ptm_eqb_eq : forall a b, ptm_eqb a b = true -> a = b.
Proof.
  intros a b H. unfold ptm_eqb in H. destruct (ptm_eq_dec a b) as [E|E]; [exact E | discriminate H].
Qed.

(* ── one acquire's holder and what the call must be handed ── *)

(* What the call is handed: what a local holds; ONE named 32-bit word of the
   block a local holds, as the memory is at the call; a global as it is at
   the call. (A word read before a write or a call on the way is not known
   to be the word the block holds when the share is taken.) *)
Inductive holder : Type :=
  | HLocal (l : Z)
  | HCell (l off : Z)
  | HGlobal (g : Z).

(* `m`, `gl`: the numbers of the memory and of the globals at the call. *)
Definition held (h : holder) (e : list (Z * ptm)) (m gl : nat) (t : ptm) : bool :=
  match h with
  | HLocal l => ptm_eqb t (plook e l)
  | HCell l off =>
      match t with
      | XM v op off' a => (op =? 40) && (off' =? off) && Nat.eqb v m && ptm_eqb a (plook e l)
      | _ => false
      end
  | HGlobal g =>
      match t with
      | XG v g' => (g' =? g) && Nat.eqb v gl
      | _ => false
      end
  end.

(* What a recorded name stands for. A plain name is a local: what the local
   holds, or a word of the PAYLOAD of the block it holds (offset 12 or more:
   an element, a field; never one of the block's three header words). The
   recorder's pseudo locals: 0xA000_0000 | local is the occupant of the
   C-319 cell that local holds, its first payload word; 0xC000_0000 | global
   is a global. *)
Definition aname (h : holder) (n : Z) : bool :=
  match h with
  | HLocal l => (l =? n) && (n <? 2684354560)
  | HCell l off =>
      ((l =? n) && (n <? 2684354560) && (12 <=? off))
      || ((n =? 2684354560 + l) && (0 <=? l) && (l <? 536870912) && (off =? 12))
  | HGlobal g => (n =? 3221225472 + g) && (0 <=? g) && (g <? 1073741824)
  end.

(* A window: a path that ends in a call of `inc`, whose operand is the
   holder's expression. *)
Definition node_ok (alloc inc : Z) (bs : list Z) (h : holder) : bool :=
  match pdeco alloc (S (length bs + 0)) bs [] [] with
  | Some (ws, FCall f) =>
      (f =? inc)
      && match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match pstk s with
             | t :: _ => held h (penv s) (pmem s) (pglo s) t
             | [] => false
             end
         | None => false
         end
  | _ => false
  end.

(* The same in the machine's own terms: the value on top of the stack is the
   holder's; `mv` and `gv` number the memory and the globals the call finds. *)
Definition handed (mem : nat -> Z -> Z -> Z) (G : nat -> Z -> Z) (mv gv : nat)
                  (h : holder) (loc : Z -> Z) (a : Z) : Prop :=
  match h with
  | HLocal l => a = loc l
  | HCell l off => a = mem mv 40 (u32 (loc l) + off)
  | HGlobal g => a = G gv g
  end.

Theorem node_sound : forall alloc inc bs h,
  node_ok alloc inc bs h = true ->
  exists ws,
    pdeco alloc (S (length bs + 0)) bs [] [] = Some (ws, FCall inc)
    /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
         qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
         exists a r, stk = a :: r /\ handed mem G mv gv h loc a.
Proof.
  intros alloc inc bs h H. unfold node_ok in H.
  destruct (pdeco alloc (S (length bs + 0)) bs [] []) as [[ws f]|] eqn:Ed; [| discriminate H].
  destruct f as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. apply Z.eqb_eq in Hf. subst f.
  exists ws. split; [reflexivity |].
  intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H].
  assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H0 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & Hl & _ & _ & Hm & Hg & _).
  destruct (pstk s) as [|t r] eqn:Et; [discriminate H |].
  exists (pden L0 G mem ret hav jv uo bo t), (map (pden L0 G mem ret hav jv uo bo) r ++ under).
  split; [subst stk; reflexivity |].
  destruct h as [l | l off | g]; cbn [held handed] in *.
  - apply ptm_eqb_eq in H. subst t. symmetry. apply Hl.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [H Ha].
    apply andb_prop in H. destruct H as [H Hv].
    apply andb_prop in H. destruct H as [Ho Hoff].
    apply Z.eqb_eq in Ho. apply Z.eqb_eq in Hoff. apply Nat.eqb_eq in Hv.
    apply ptm_eqb_eq in Ha. subst op1 off1 v1 a1.
    cbn [pden]. rewrite <- Hl. rewrite Hm. reflexivity.
  - destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
      try discriminate H.
    apply andb_prop in H. destruct H as [Hx Hv].
    apply Z.eqb_eq in Hx. apply Nat.eqb_eq in Hv. subst g1 v1.
    cbn [pden]. rewrite Hg. reflexivity.
Qed.

(* ── the frame: every acquire has its own call ── *)

(* `n` bytes of `bs` from byte `a`. *)
Definition sub (bs : list Z) (a n : nat) : list Z := firstn n (skipn a bs).

(* One instruction off the front, for a walk over a whole body: `step1`,
   and the two tail calls it does not know (`return_call` 0x12 with a
   function index, `return_call_indirect` 0x13 with a type and a table). *)
Definition step1x (bs : list Z) : option (list Z) :=
  match bs with
  | [] => None
  | op :: r =>
      if op =? 18 then
        match uleb 5 r with Some (_, r') => Some r' | None => None end
      else if op =? 19 then
        match uleb 5 r with
        | Some (_, r1) => match uleb 5 r1 with Some (_, r2) => Some r2 | None => None end
        | None => None
        end
      else
        match step1 bs with Some (_, r') => Some r' | None => None end
  end.

(* Byte `a` of `bs` is where an instruction starts (`step1x` walks to it). *)
Fixpoint starts (fuel : nat) (bs : list Z) (a : nat) : bool :=
  match a with
  | O => true
  | S _ =>
      match fuel with
      | O => false
      | S f =>
          match step1x bs with
          | Some r =>
              let used := (length bs - length r)%nat in
              if (used <=? a)%nat && (0 <? used)%nat then starts f r (a - used) else false
          | None => false
          end
      end
  end.

(* One acquire's certificate: its holder, and its window as a start and a
   length in the body. *)
Definition cert : Type := (holder * nat * nat)%type.

Definition cert_ok (alloc inc : Z) (body : list Z) (c : cert) : bool :=
  let '(h, a, n) := c in
  (a + n <=? length body)%nat
  && starts (S (length body)) body a
  && node_ok alloc inc (sub body a n) h.

(* ── two acquires, one call: the two arms of an `if` ──

   A frame may record "one share on x on this arm, one on y on the other":
   the two events never happen in one run, and the function serves both with
   one call placed after the arms meet. Two certificates may end in the same
   call only in that shape, read from the bytes: one window comes out of the
   first arm of an `if` through its `else`, the other starts in that `if`'s
   second arm and comes out through its `end`. *)

(* The first `else` or `end` in `bs` of a block `bs` does not open: which of
   the two (`true` for `else`), and the byte it stands at, counted from
   `pos` (GuardPath.v's `step1t` knows each instruction's length). *)
Fixpoint leaves (fuel : nat) (depth : Z) (bs : list Z) (pos : nat) : option (bool * nat) :=
  match fuel with
  | O => None
  | S f =>
      match step1t bs with
      | None => None
      | Some (w, r) =>
          let used := (length bs - length r)%nat in
          match w with
          | WOpen => leaves f (depth + 1) r (pos + used)
          | WEnd => if depth =? 0 then Some (false, pos) else leaves f (depth - 1) r (pos + used)
          | WElse => if depth =? 0 then Some (true, pos) else leaves f depth r (pos + used)
          | _ => leaves f depth r (pos + used)
          end
      end
  end.

(* `c1` and `c2` end in the same call; `c1`'s window comes to an `else` it
   did not open, at byte `e`; `c2`'s window starts after `e` and the first
   `end` it did not open is the `end` that closes the arm after `e`. So
   `c2` starts inside the second arm of the `if` whose first arm `c1` runs
   through: a run of the function reaches the call through one of the two
   arms, not both. *)
Definition arms_of_one_if (body : list Z) (c1 c2 : cert) : bool :=
  let '(_, a1, n1) := c1 in
  let '(_, a2, n2) := c2 in
  Nat.eqb (a1 + n1) (a2 + n2)
  && match leaves (S n1) 0 (sub body a1 n1) a1 with
     | Some (true, e) =>
         (e <? a2)%nat
         && match leaves (S (length body)) 0 (skipn (S e) body) (S e),
                  leaves (S n2) 0 (sub body a2 n2) a2 with
            | Some (false, p), Some (false, q) => Nat.eqb p q
            | _, _ => false
            end
     | _ => false
     end.

(* The pairs of certificates (by their place in the list) the frame's record
   holds as one alternative: one event on this arm, one on the other. *)
Fixpoint pair_in (i j : nat) (ps : list (nat * nat)) : bool :=
  match ps with
  | [] => false
  | (a, b) :: r =>
      (Nat.eqb a i && Nat.eqb b j) || (Nat.eqb a j && Nat.eqb b i) || pair_in i j r
  end.

(* Certificates number `i` and `j`: different calls, or a pair the record
   holds as an alternative whose windows are the two arms of one `if`. *)
Definition share_ok (body : list Z) (ps : list (nat * nat))
                    (i : nat) (c1 : cert) (j : nat) (c2 : cert) : bool :=
  let '(_, a1, n1) := c1 in
  let '(_, a2, n2) := c2 in
  negb (Nat.eqb (a1 + n1) (a2 + n2))
  || (pair_in i j ps && (arms_of_one_if body c1 c2 || arms_of_one_if body c2 c1)).

Fixpoint shares_from (body : list Z) (ps : list (nat * nat))
                     (i : nat) (c : cert) (j : nat) (r : list cert) : bool :=
  match r with
  | [] => true
  | d :: r' => share_ok body ps i c j d && shares_from body ps i c (S j) r'
  end.

(* Every two certificates of the list, the first being number `i`. *)
Fixpoint shares_ok (body : list Z) (ps : list (nat * nat)) (i : nat) (cs : list cert) : bool :=
  match cs with
  | [] => true
  | c :: r => shares_from body ps i c (S i) r && shares_ok body ps (S i) r
  end.

(* `ps` lists the alternatives: with none, no two acquires share a call. *)
Definition acquire_alt (alloc inc : Z) (body : list Z) (cs : list cert)
                       (ps : list (nat * nat)) : bool :=
  forallb (cert_ok alloc inc body) cs && shares_ok body ps O cs.

Definition acquire_ok (alloc inc : Z) (body : list Z) (cs : list cert) : bool :=
  acquire_alt alloc inc body cs [].

Theorem acquire_alt_sound : forall alloc inc body cs ps,
  acquire_alt alloc inc body cs ps = true ->
  (forall h a n, In (h, a, n) cs ->
     (a + n <= length body)%nat
     /\ exists ws,
          pdeco alloc (S (length (sub body a n) + 0)) (sub body a n) [] [] = Some (ws, FCall inc)
          /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
               qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
               exists x r, stk = x :: r /\ handed mem G mv gv h loc x)
  /\ shares_ok body ps O cs = true.
Proof.
  intros alloc inc body cs ps H. unfold acquire_alt in H.
  apply andb_prop in H. destruct H as [Hall Hd]. split; [| exact Hd].
  intros h a n Hin. rewrite forallb_forall in Hall.
  pose proof (Hall (h, a, n) Hin) as Hc. unfold cert_ok in Hc.
  apply andb_prop in Hc. destruct Hc as [Hc Hn].
  apply andb_prop in Hc. destruct Hc as [Hlen _].
  apply Nat.leb_le in Hlen. split; [exact Hlen |].
  exact (node_sound alloc inc (sub body a n) h Hn).
Qed.

(* With no alternative listed: no two acquires share a call. *)
Theorem acquire_sound : forall alloc inc body cs,
  acquire_ok alloc inc body cs = true ->
  (forall h a n, In (h, a, n) cs ->
     (a + n <= length body)%nat
     /\ exists ws,
          pdeco alloc (S (length (sub body a n) + 0)) (sub body a n) [] [] = Some (ws, FCall inc)
          /\ forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
               qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
               exists x r, stk = x :: r /\ handed mem G mv gv h loc x)
  /\ shares_ok body [] O cs = true.
Proof.
  intros alloc inc body cs H. exact (acquire_alt_sound alloc inc body cs [] H).
Qed.

Print Assumptions acquire_alt_sound.

(* ── a share taken on what a call handed back ──

   `x = f(x, ..)` and then `rc_inc(x)`: the record names the share after the
   variable, and the instruction is handed the RESULT of a call. That result
   is the variable's value when the function called hands back the parameter
   it was given — which is read from that function's own bytes. *)

(* The body hands back parameter `p` on every exit: `p` is never assigned;
   every `return`, and the `end` that closes the body, directly follows
   `local.get p`; there is no tail call, no `br_table`, and no branch whose
   label reaches the body itself. `prev`: the instruction before was
   `local.get p`. Computed, with no theorem of its own: nothing in these
   files gives a whole function body a meaning. *)
Fixpoint ret_walk (fuel : nat) (p : Z) (depth : Z) (prev : bool) (bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => false
      | op :: r =>
          if (op =? 18) || (op =? 19) || (op =? 14) then false
          else if op =? 15 then prev && ret_walk f p depth false r
          else if (op =? 12) || (op =? 13) then
            match uleb 5 r with
            | Some (l, r') => (l <? depth) && ret_walk f p depth false r'
            | None => false
            end
          else if op =? 32 then
            match uleb 5 r with
            | Some (x, r') => ret_walk f p depth (x =? p) r'
            | None => false
            end
          else
            match step1 bs with
            | Some (w, r') =>
                match w with
                | WSet x => negb (x =? p) && ret_walk f p depth false r'
                | WOpen => ret_walk f p (depth + 1) false r'
                | WEnd =>
                    if depth =? 0 then prev && (match r' with [] => true | _ :: _ => false end)
                    else ret_walk f p (depth - 1) false r'
                | _ => ret_walk f p depth false r'
                end
            | None => false
            end
      end
  end.

Definition returns_param_ok (fbody : list Z) (p : Z) : bool :=
  ret_walk (S (length fbody)) p 0 false fbody.

(* A certificate of this kind: the local `l` whose value is passed; which
   parameter (`k`, from 0) of how many (`np`); a first window (start `a`,
   length `n1`) that ends in the call of `f`; a second (the `n2` bytes after
   it) that ends in the call of the rc_inc routine; `f` and its body. *)
Definition rcert : Type := (Z * nat * nat * nat * nat * nat * Z * list Z)%type.

Definition rcert_ok (alloc inc : Z) (body : list Z) (c : rcert) : bool :=
  let '(l, k, np, a, n1, n2, f, fb) := c in
  let w1 := sub body a n1 in
  let w2 := sub body (a + n1) n2 in
  (a + n1 + n2 <=? length body)%nat
  && starts (S (length body)) body a
  && (k <? np)%nat
  && negb (f =? inc)
  && returns_param_ok fb (Z.of_nat k)
  && match pdeco alloc (S (length w1 + 0)) w1 [] [] with
     | Some (ws, FCall g) =>
         (g =? f)
         && match prun ws (mkP [] [] [] O O O []) with
            | Some s =>
                match nth_error (pstk s) (np - 1 - k) with
                | Some t => ptm_eqb t (plook (penv s) l)
                | None => false
                end
            | None => false
            end
     | _ => false
     end
  && match pdeco alloc (S (length w2 + 0)) w2 [] [] with
     | Some (ws, FCall g) =>
         (g =? inc)
         && match prun ws (mkP [] [XJ O] [] 1 O O []) with
            | Some s =>
                match pstk s with
                | t :: _ => ptm_eqb t (XJ O)
                | [] => false
                end
            | None => false
            end
     | _ => false
     end.

(* What `rcert_ok` computed, in the machine's terms. In every run of the
   first window that reaches the call of `f`, the value `np - 1 - k` below
   the top of the stack (the call's parameter `k`) is the value local `l`
   holds; and in every run of the second window from a stack with a value
   `R` on top (what that call left), the rc_inc routine is handed `R`. That
   `R` IS the parameter is `returns_param_ok`'s reading of `f`'s body, and
   that `f` takes `np` parameters and leaves one value is the module's type
   section, which the script reads. That `fb` is the body of function `f`
   is, like `body` being the frame's, what the script cut from the module:
   nothing here checks it. *)
Theorem rcert_sound : forall alloc inc body l k np a n1 n2 f fb,
  rcert_ok alloc inc body (l, k, np, a, n1, n2, f, fb) = true ->
  returns_param_ok fb (Z.of_nat k) = true
  /\ exists ws1 ws2,
       pdeco alloc (S (length (sub body a n1) + 0)) (sub body a n1) [] [] = Some (ws1, FCall f)
       /\ pdeco alloc (S (length (sub body (a + n1) n2) + 0)) (sub body (a + n1) n2) [] [] = Some (ws2, FCall inc)
       /\ (forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
             qrun G mem ret hav jv uo bo ws1 (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
             nth_error stk (np - 1 - k) = Some (loc l))
       /\ (forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
             qrun G mem ret hav jv uo bo ws2 (L0, jv O :: under, 1%nat, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
             exists r, stk = jv O :: r).
Proof.
  intros alloc inc body l k np a n1 n2 f fb H. unfold rcert_ok in H.
  apply andb_prop in H. destruct H as [H H2].
  apply andb_prop in H. destruct H as [H H1].
  apply andb_prop in H. destruct H as [_ Hret].
  split; [exact Hret |].
  destruct (pdeco alloc (S (length (sub body a n1) + 0)) (sub body a n1) [] []) as [[ws1 f1]|] eqn:Ed1;
    [| discriminate H1].
  destruct f1 as [| | off1 w1 | off1 w1 | g1]; try discriminate H1.
  apply andb_prop in H1. destruct H1 as [Hg1 H1]. apply Z.eqb_eq in Hg1. subst g1.
  destruct (pdeco alloc (S (length (sub body (a + n1) n2) + 0)) (sub body (a + n1) n2) [] []) as [[ws2 f2]|] eqn:Ed2;
    [| discriminate H2].
  destruct f2 as [| | off2 w2 | off2 w2 | g2]; try discriminate H2.
  apply andb_prop in H2. destruct H2 as [Hg2 H2]. apply Z.eqb_eq in Hg2. subst g2.
  exists ws1, ws2. split; [reflexivity |]. split; [reflexivity |]. split.
  - intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
    destruct (prun ws1 (mkP [] [] [] O O O [])) as [s|] eqn:Es; [| discriminate H1].
    assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
    { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
      repeat split; auto. }
    pose proof (prun_sound L0 G mem ret hav jv uo bo ws1 under _ _ s _ H0 Es Hrun) as Hs.
    cbn [sim] in Hs. destruct Hs as (Hstk & Hl & _).
    destruct (nth_error (pstk s) (np - 1 - k)) as [t|] eqn:En; [| discriminate H1].
    apply ptm_eqb_eq in H1. subst t.
    subst stk. rewrite nth_error_app1.
    + rewrite (map_nth_error (pden L0 G mem ret hav jv uo bo) _ _ En). rewrite Hl. reflexivity.
    + rewrite length_map. apply nth_error_Some. rewrite En. discriminate.
  - intros L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
    destruct (prun ws2 (mkP [] [XJ O] [] 1 O O [])) as [s|] eqn:Es; [| discriminate H2].
    assert (H0 : sim L0 G mem ret hav jv uo bo under (mkP [] [XJ O] [] 1 O O [])
                     (L0, jv O :: under, 1%nat, O, O, [])).
    { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
      repeat split; auto. }
    pose proof (prun_sound L0 G mem ret hav jv uo bo ws2 under _ _ s _ H0 Es Hrun) as Hs.
    cbn [sim] in Hs. destruct Hs as (Hstk & _).
    destruct (pstk s) as [|t r] eqn:Et; [discriminate H2 |].
    apply ptm_eqb_eq in H2. subst t.
    exists (map (pden L0 G mem ret hav jv uo bo) r ++ under).
    subst stk. reflexivity.
Qed.

Print Assumptions rcert_sound.

(* The frame, with certificates of both kinds: every one holds, and every
   two of them end in different calls or are a listed alternative in the two
   arms of one `if`. A certificate of the second kind takes its place among
   the others by its second window. *)
Definition rplace (c : rcert) : cert :=
  let '(l, _, _, a, n1, n2, _, _) := c in (HLocal l, (a + n1)%nat, n2).

Definition acquire_full (alloc inc : Z) (body : list Z) (cs : list cert)
                        (ps : list (nat * nat)) (rs : list rcert) : bool :=
  forallb (cert_ok alloc inc body) cs
  && forallb (rcert_ok alloc inc body) rs
  && shares_ok body ps O (cs ++ map rplace rs).

(* ── the record's names ──

   `evs`: the names of the frame's named acquires that have a certificate of
   the first kind, in the record's order; certificate number i is acquire
   number i's, and its holder is one that acquire's name stands for. (A
   certificate of the second kind carries its local itself.) Without this
   the frame says only that calls exist that are handed SOME holders: which
   acquire is which holder's would be the proposer's word. *)
Fixpoint named_ok (evs : list Z) (cs : list cert) : bool :=
  match evs, cs with
  | [], [] => true
  | n :: r, c :: s => aname (fst (fst c)) n && named_ok r s
  | _, _ => false
  end.

Definition acquire_named (alloc inc : Z) (body : list Z) (evs : list Z) (cs : list cert)
                         (ps : list (nat * nat)) (rs : list rcert) : bool :=
  acquire_full alloc inc body cs ps rs && named_ok evs cs.

Lemma named_ok_sound : forall evs cs,
  named_ok evs cs = true ->
  Forall2 (fun n c => aname (fst (fst c)) n = true) evs cs.
Proof.
  induction evs as [|n r IH]; intros [|c s] H; cbn [named_ok] in H; try discriminate H.
  - constructor.
  - apply andb_prop in H. destruct H as [Hn Hr]. constructor; [exact Hn | exact (IH s Hr)].
Qed.

Theorem acquire_named_sound : forall alloc inc body evs cs ps rs,
  acquire_named alloc inc body evs cs ps rs = true ->
  acquire_full alloc inc body cs ps rs = true
  /\ Forall2 (fun n c => aname (fst (fst c)) n = true) evs cs.
Proof.
  intros alloc inc body evs cs ps rs H. unfold acquire_named in H.
  apply andb_prop in H. destruct H as [Hf Hn].
  split; [exact Hf | exact (named_ok_sound evs cs Hn)].
Qed.

Theorem acquire_full_sound : forall alloc inc body cs ps rs,
  acquire_full alloc inc body cs ps rs = true ->
  forallb (cert_ok alloc inc body) cs = true
  /\ (forall c, In c rs -> rcert_ok alloc inc body c = true)
  /\ shares_ok body ps O (cs ++ map rplace rs) = true.
Proof.
  intros alloc inc body cs ps rs H. unfold acquire_full in H.
  apply andb_prop in H. destruct H as [H Hs].
  apply andb_prop in H. destruct H as [Hc Hr].
  split; [exact Hc |]. split; [| exact Hs].
  intros c Hin. rewrite forallb_forall in Hr. exact (Hr c Hin).
Qed.

(* ── the other answer: too few calls ── *)

(* How many instructions of `bs` are a call of function `f`, a tail call
   counted too (every instruction is walked; `None` when one is not read). *)
Fixpoint count_calls (fuel : nat) (f : Z) (bs : list Z) (acc : nat) : option nat :=
  match fuel with
  | O => None
  | S k =>
      match bs with
      | [] => Some acc
      | op :: r =>
          match step1x bs with
          | None => None
          | Some rest =>
              let hit :=
                if (op =? 16) || (op =? 18) then
                  match uleb 5 r with
                  | Some (x, _) => x =? f
                  | None => false
                  end
                else false in
              count_calls k f rest (if hit then S acc else acc)
          end
      end
  end.

(* The body holds fewer calls of the rc_inc routine than the frame records
   named acquires: whatever windows are proposed, some acquire has no call
   of its own. Computed, with no theorem of its own tying it to
   `acquire_ok` (a window's call is one of the calls counted here: both
   read the body's instructions the same way). *)
Definition acquire_short (inc : Z) (body : list Z) (acquires : nat) : bool :=
  match count_calls (S (length body)) inc body O with
  | Some c => (c <? acquires)%nat
  | None => false
  end.

(* ── `local.get 3 ; local.set 10 ; local.get 10 ; call 10`: the value local 3
     holds is handed to the rc_inc routine (index 10), through local 10 ── *)
Example acquire_through_a_copy :
  acquire_ok 7 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] [ (HLocal 3, 3%nat, 8%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Controls: the same call is not an acquire on local 4; a window that does
   not start at an instruction is refused; two acquires do not share one
   call; and a call of another function is not the rc_inc routine's. *)
Example refuses_another_local :
  acquire_ok 7 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] [ (HLocal 4, 3%nat, 8%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_window_inside_an_instruction :
  acquire_ok 7 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] [ (HLocal 10, 8%nat, 3%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_shared_call :
  acquire_ok 7 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ]
    [ (HLocal 3, 3%nat, 8%nat); (HLocal 10, 7%nat, 4%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_another_callee :
  acquire_ok 7 11 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] [ (HLocal 3, 3%nat, 8%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* ── `local.get 0 ; if (result i32) ; local.get 4 ; else ; local.get 7 ; end ;
      local.set 11 ; local.get 11 ; call 10`: a share on local 4 on the first
      arm, on local 7 on the second, and one call for both ── *)
Example two_arms_share_one_call :
  acquire_alt 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 4, 4%nat, 12%nat); (HLocal 7, 7%nat, 9%nat) ] [ (0%nat, 1%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* One arm alone: a window that starts inside the first arm and comes out
   through its `else` is a path to the call. *)
Example one_arm_alone :
  acquire_ok 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 4, 4%nat, 12%nat) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Controls: the same two windows share no call when the record lists no
   alternative; the second arm does not hand the call local 4; two windows
   out of the same arm share no call, listed or not; and a window that
   starts after the arms met shares the call with neither arm. *)
Example refuses_two_arms_not_listed :
  acquire_ok 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 4, 4%nat, 12%nat); (HLocal 7, 7%nat, 9%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example the_other_arm_holds_another_local :
  acquire_ok 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 4, 7%nat, 9%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_two_windows_of_one_arm :
  acquire_alt 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 7, 7%nat, 9%nat); (HLocal 7, 7%nat, 9%nat) ] [ (0%nat, 1%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_window_after_the_arms :
  acquire_alt 9 10 [ 32; 0; 4; 127; 32; 4; 5; 32; 7; 11; 33; 11; 32; 11; 16; 10 ]
    [ (HLocal 4, 4%nat, 12%nat); (HLocal 11, 12%nat, 4%nat) ] [ (0%nat, 1%nat) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The same body has one call of the rc_inc routine: too few for two
   acquires, enough for one. *)
Example one_call_is_short_of_two_acquires :
  acquire_short 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] 2 = true.
Proof. vm_compute. reflexivity. Qed.

Example one_call_is_not_short_of_one_acquire :
  acquire_short 10 [ 65; 0; 26; 32; 3; 33; 10; 32; 10; 16; 10; 32; 10; 26 ] 1 = false.
Proof. vm_compute. reflexivity. Qed.

(* ── a share taken on what a call handed back ──

   `local.get 3 ; local.get 5 ; call 9 ; local.set 3 ; local.get 3 ; call 7`:
   function 9 takes two parameters and its body is `local.get 0 ; end`, so
   what it leaves is the value local 3 held, and the rc_inc routine (7) is
   handed that. *)
Example hands_its_parameter_back : returns_param_ok [ 32; 0; 11 ] 0 = true.
Proof. vm_compute. reflexivity. Qed.

Example hands_it_back_on_an_early_return : returns_param_ok [ 32; 0; 15; 32; 0; 11 ] 0 = true.
Proof. vm_compute. reflexivity. Qed.

Example a_share_on_what_the_call_handed_back :
  acquire_full 4 7 [ 32; 3; 32; 5; 16; 9; 33; 3; 32; 3; 16; 7; 11 ] [] []
    [ (3, 0%nat, 2%nat, 0%nat, 6%nat, 6%nat, 9, [ 32; 0; 11 ]) ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Refused: a body that hands back another parameter; one that assigns the
   parameter first; one that leaves through a branch; one whose `return`
   follows something else. *)
Example refuses_another_parameter : returns_param_ok [ 32; 1; 11 ] 0 = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_an_assigned_parameter : returns_param_ok [ 32; 1; 33; 0; 32; 0; 11 ] 0 = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_branch_out_of_the_body :
  returns_param_ok [ 2; 64; 32; 1; 12; 1; 11; 32; 0; 11 ] 0 = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_return_of_something_else :
  returns_param_ok [ 32; 1; 15; 32; 0; 11 ] 0 = false.
Proof. vm_compute. reflexivity. Qed.

(* Refused: the certificate names the parameter the callee does not hand
   back; the local it names is not the one passed there; the rc_inc routine
   is handed something other than what the call left; and a call that is
   already another certificate's. *)
Example refuses_the_wrong_parameter :
  acquire_full 4 7 [ 32; 3; 32; 5; 16; 9; 33; 3; 32; 3; 16; 7; 11 ] [] []
    [ (5, 1%nat, 2%nat, 0%nat, 6%nat, 6%nat, 9, [ 32; 0; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_local_not_passed_there :
  acquire_full 4 7 [ 32; 3; 32; 5; 16; 9; 33; 3; 32; 3; 16; 7; 11 ] [] []
    [ (5, 0%nat, 2%nat, 0%nat, 6%nat, 6%nat, 9, [ 32; 0; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_share_on_something_else :
  acquire_full 4 7 [ 32; 3; 32; 5; 16; 9; 33; 3; 32; 5; 16; 7; 11 ] [] []
    [ (3, 0%nat, 2%nat, 0%nat, 6%nat, 6%nat, 9, [ 32; 0; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_call_another_certificate_has :
  acquire_full 4 7 [ 32; 3; 32; 5; 16; 9; 33; 3; 32; 3; 16; 7; 11 ]
    [ (HLocal 3, 6%nat, 6%nat) ] []
    [ (3, 0%nat, 2%nat, 0%nat, 6%nat, 6%nat, 9, [ 32; 0; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.
