(* Almide trust spine — a write's statement read off the function's TREE,
   through calls of other functions.

   GuardWrites.v's `judged_path` takes the path rule's statement of a window
   of BYTES (GuardPath.v's `path_vc`) and ties it to the tree by a second
   computation (`same_reading`). The rule's reading of bytes stops at a call
   of any function but the allocator, so a write whose block was allocated
   before such a call -- `x = alloc(n) ; f(y) ; x[..] = v` -- has no window
   and no statement, though nothing the call does can change which block the
   local holds.

   GuardPathAdequate.v's theorem `adequate` is already about a path read off
   the tree EITHER way (`walk calls`): with `calls`, a call of another
   function on the way takes its operands, leaves an unknown value, and
   memory and the globals are unknown after it; the locals, and the blocks
   the path allocated, are what they were. So here the statement is asked of
   the tree's own reading, and no bytes are read:

     `tree_reading_c`  the path from byte `a` to the access at byte `p`,
                       read off the tree, passing calls;
     `tree_vc`         that path's verification condition (the path rule's
                       own `pplan` and `vc_body`, unchanged);
     `adequate_tree`   what it says of every run of the tree;
     `judged_through`  a write into a block the path allocated is `judged`
                       (GuardWrites.v), and so counts in `writes_kept` and in
                       the theorems through the calls (GuardCompose.v).

   What it does NOT say: nothing about what the call passed did. In
   `writes_kept` and `exec_keeps` that is the premise about calls, as for
   every call of the function. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites.
Import ListNotations.
Open Scope Z_scope.

Definition tree_reading_c (alloc : Z) (a p : nat) (tree : list node) : wres :=
  match find (fuel_of tree) a tree with
  | Some suf => if has p suf then walk true alloc p (fuel_of tree) suf [] else WBad
  | None => WBad
  end.

(* The access the tree reads at the path's end. *)
Definition reading_fin (alloc : Z) (a p : nat) (tree : list node) : option fin :=
  match tree_reading_c alloc a p tree with
  | WFound _ fi => Some fi
  | _ => None
  end.

Definition tree_vc (alloc : Z) (a p : nat) (tree : list node) (dst : bool) (w : why) : Prop :=
  match tree_reading_c alloc a p tree with
  | WFound ws fi =>
      match pplan ws fi dst w with
      | Some pl =>
          forall L0 G mem ret hav jv uo bo,
            (forall v a', 0 <= mem v 40 a' < M32) ->
            vc_body L0 G mem ret hav jv uo bo pl
      | None => False
      end
  | _ => False
  end.

Lemma tree_vc_intro : forall alloc a p tree dst w ws fi pl,
  tree_reading_c alloc a p tree = WFound ws fi ->
  pplan ws fi dst w = Some pl ->
  (forall L0 G mem ret hav jv uo bo,
     (forall v a', 0 <= mem v 40 a' < M32) -> vc_body L0 G mem ret hav jv uo bo pl) ->
  tree_vc alloc a p tree dst w.
Proof.
  intros alloc a p tree dst w ws fi pl Hd Hp H. unfold tree_vc. rewrite Hd, Hp. exact H.
Qed.

Theorem adequate_tree : forall alloc a p tree dst w,
  incb (poss tree) = true ->
  tree_vc alloc a p tree dst w ->
  exists ws fi,
    tree_reading_c alloc a p tree = WFound ws fi
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs fi <= length (cstk x))%nat ->
         exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says O alloc tree (now_mem ws) w tr x lo n.
Proof.
  intros alloc a p tree dst w Hinc Hvc. unfold tree_vc in Hvc.
  destruct (tree_reading_c alloc a p tree) as [ws fi | acc |] eqn:Ht; try contradiction.
  destruct (pplan ws fi dst w) as [pl|] eqn:Ep; [| contradiction].
  exists ws, fi. split; [reflexivity |].
  unfold tree_reading_c in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  intros uo bo O fuel s tr o Hr x Hx Hlen.
  exact (adequate uo bo O true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
           ws fi dst w pl Hr (incb_nodup _ Hinc) Ef Eh Ht Ep Hvc x Hx Hlen).
Qed.

Print Assumptions adequate_tree.

(* A write into a block the path allocated, a call of another function
   between the allocation and the write or not. *)
Lemma judged_through : forall alloc H0 a p tree k fi,
  incb (poss tree) = true ->
  reading_fin alloc a p tree = Some fi ->
  tree_vc alloc a p tree true (WFresh k) ->
  judged alloc H0 tree (p, fi).
Proof.
  intros alloc H0 a p tree k fi Hinc Ef Hvc.
  destruct (adequate_tree alloc a p tree true (WFresh k) Hinc Hvc) as (ws & fi' & Ht & Hrun).
  unfold reading_fin in Ef. rewrite Ht in Ef. injection Ef as ->.
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx Hn) as (lo & n & Hc & Hsays).
  exists lo, n. split; [exact Hc |].
  cbn [says] in Hsays. destruct Hsays as (q & y & sz & Hq & Ha & Hy & Hins & Hb).
  intros Hsp z Hz. left.
  destruct (Hins (Hsp q y sz Hq Ha Hy Hb)) as [En | [H1 H2]]; [lia |].
  exists q, y, sz. split; [exact Hq |]. split; [exact Ha |]. split; [exact Hy |]. split; [exact Hb |].
  unfold PAYLOAD in *. lia.
Qed.

Print Assumptions judged_through.

(* The verification condition, as GuardPath.v's `path_auto` proves a
   window's: the two computations, then the arithmetic. *)
Ltac tree_auto :=
  lazymatch goal with
  | |- tree_vc ?alloc ?a ?p ?tree ?dst ?why =>
      let d := eval vm_compute in (tree_reading_c alloc a p tree) in
      lazymatch d with
      | WFound ?w ?f =>
          let q := eval vm_compute in (pplan w f dst why) in
          lazymatch q with
          | Some ?pl =>
              apply (tree_vc_intro alloc a p tree dst why w f pl);
              [ vm_compute; reflexivity | vm_compute; reflexivity | ]
          | None => fail "the access has no such range, or the statement names an allocation the path does not make"
          end
      | _ => fail "the tree gives no path there"
      end
  end;
  let L0 := fresh "L0" in
  let G := fresh "G" in
  let mem := fresh "mem" in
  let ret := fresh "ret" in
  let hav := fresh "hav" in
  let jv := fresh "jv" in
  let uo := fresh "uo" in
  let bo := fresh "bo" in
  let Hmem := fresh "Hmem" in
  intros L0 G mem ret hav jv uo bo Hmem;
  cbv [vc_body imp holds inside rlo rlen pden usem bsem u32 u64 s32 s64 fst snd];
  name_loads Hmem;
  intros;
  path_arith.

(* ══ EXAMPLE ═══════════════════════════════════════════════════════════ *)

(* `i32.const 16 ; call 7 (the allocator) ; local.set 2 ; local.get 1 ;
   call 9 ; drop ; local.get 2 ; i32.const 5 ; i32.store offset=12 ; end`:
   a block of sixteen bytes is allocated, ANOTHER function is called, and
   then a word is stored in the block's first payload bytes. GuardPath.v's
   rule reads no window across `call 9`; the tree's reading passes it, and
   the store is into the block the path allocated, in every run. *)
Definition ex_sig9 (x : Z) : option (nat * nat) :=
  if x =? 7 then Some (1%nat, 1%nat) else if x =? 9 then Some (1%nat, 1%nat) else None.

Definition ex_body9 (off : Z) : list Z :=
  [ 65; 16; 16; 7; 33; 2; 32; 1; 16; 9; 26; 32; 2; 65; 5; 54; 2; off; 11 ].

Definition ex_through : list node :=
  match parse_body ex_sig9 (fun _ => None) (ex_body9 12) with
  | Some ns => ns
  | None => []
  end.

Example the_tree_is_read_through : length ex_through = 9%nat.
Proof. vm_compute. reflexivity. Qed.

Example the_plain_reading_stops_at_the_call : tree_reading 7 0 15 ex_through = WBad.
Proof. vm_compute. reflexivity. Qed.

Example a_store_after_a_call_is_into_the_block_allocated_before_it :
  judged 7 0 ex_through (15%nat, FStore 12 4).
Proof.
  apply (judged_through 7 0 0 15 ex_through 0 (FStore 12 4)).
  - vm_compute. reflexivity.
  - vm_compute. reflexivity.
  - tree_auto.
Qed.

(* Controls. Sixteen bytes were asked for: a word stored at offset 28, the
   first past them, is not proved inside the block. And a local the call's
   result is assigned to is no longer the block: `i32.const 16 ; call 7 ;
   local.set 2 ; local.get 1 ; call 9 ; local.set 2 ; local.get 2 ; ...`. *)
Definition ex_through_past : list node :=
  match parse_body ex_sig9 (fun _ => None) (ex_body9 28) with
  | Some ns => ns
  | None => []
  end.

Goal tree_vc 7 0 15 ex_through_past true (WFresh 0).
Proof. Fail tree_auto. Abort.

Definition ex_through_reset : list node :=
  match parse_body ex_sig9 (fun _ => None)
          [ 65; 16; 16; 7; 33; 2; 32; 1; 16; 9; 33; 2; 32; 2; 65; 5; 54; 2; 12; 11 ] with
  | Some ns => ns
  | None => []
  end.

Goal tree_vc 7 0 16 ex_through_reset true (WFresh 0).
Proof. Fail tree_auto. Abort.
