(* Almide trust spine — the static-address rule asked of the function's TREE,
   a call of another function on the way or not.

   GuardStatic.v's `static_ok` reads a window of the body's bytes, and that
   reading passes no call but the allocator's. A function that hands a
   buffer at a fixed address to the host and then reads what the host left
   there (`i32.const 65808 ; local.set 3 ; ... ; call fd_write ; ... ;
   local.get 3 ; i32.load offset=16`) is not read: the window stops at the
   call, and behind the call the local is an unknown.

   The tree's own reading (GuardThrough.v's `tree_reading_c`) passes a call:
   its operands taken, memory and the globals new, an unknown value left if
   it leaves one, and NO LOCAL OF THIS FUNCTION TOUCHED. So the constant a
   local was given before the call is still what it holds after.

     `static_tree_ok`        the tree gives a path from byte `a` to the access
                             at byte `p`, a call on the way or not; run as
                             GuardPath.v's `prun` runs a path, the expression
                             the access is addressed by is a constant `c`
                             (through additions of constants), and
                             `c + off + width <= H0`.

     `static_tree_adequate`  then, in EVERY run of the function's tree, each
                             time the run stands at the access with its
                             operands on the stack, the bytes the access
                             touches lie in `[0, H0)`.

   What it does NOT say is what GuardStatic.v does not say: that `H0` is
   where the heap starts and that no block lies below it. And of the call
   passed: nothing. The statement is about where THIS function's access
   falls, whatever the callee did. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardThrough.
Import ListNotations.
Open Scope Z_scope.

Definition static_tree_ok (alloc H0 : Z) (a p : nat) (tree : list node) : bool :=
  match tree_reading_c alloc a p tree with
  | WFound ws f =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match acc_of f, addr_of f (pstk s) with
          | Some (off, wd), Some A =>
              match const_addr A with
              | Some c => (0 <=? off) && (0 <=? wd) && (c + off + wd <=? H0)
              | None => false
              end
          | _, _ => false
          end
      | None => false
      end
  | _ => false
  end.

(* GuardStatic.v's `static_sound`, of a list of path instructions however it
   was read. *)
Lemma static_ws_sound : forall H0 ws f s off wd A c,
  prun ws (mkP [] [] [] O O O []) = Some s ->
  acc_of f = Some (off, wd) ->
  addr_of f (pstk s) = Some A ->
  const_addr A = Some c ->
  0 <= off -> 0 <= wd -> c + off + wd <= H0 ->
  forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
    qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
    exists a,
      (match f with
       | FLoad _ _ => exists r, stk = a :: r
       | FStore _ _ => exists x r, stk = x :: a :: r
       | _ => False
       end)
      /\ 0 <= u32 a + off
      /\ u32 a + off + wd <= H0.
Proof.
  intros H0 ws f s off wd A c Es Eacc Ea Ec Hoff Hwd Hle
         L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H1 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H1 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _).
  pose proof (const_addr_says L0 G mem ret hav jv uo bo A c Ec) as Hc.
  assert (Hc0 : 0 <= c).
  { rewrite <- Hc. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. }
  exists (pden L0 G mem ret hav jv uo bo A). rewrite Hc.
  split; [| split; lia].
  destruct f as [| | o1 w1 | o1 w1 | g]; cbn [addr_of] in Ea; try discriminate Ea.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    injection Ea as Ea. subst t0.
    exists (map (pden L0 G mem ret hav jv uo bo) r0 ++ under). subst stk. reflexivity.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    destruct r0 as [|t1 r1]; [discriminate Ea |].
    injection Ea as Ea. subst t1.
    exists (pden L0 G mem ret hav jv uo bo t0), (map (pden L0 G mem ret hav jv uo bo) r1 ++ under).
    subst stk. reflexivity.
Qed.

Theorem static_tree_adequate : forall alloc H0 a p tree,
  static_tree_ok alloc H0 a p tree = true ->
  incb (poss tree) = true ->
  exists f off wd,
    reading_fin alloc a p tree = Some f
    /\ acc_of f = Some (off, wd)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ 0 <= u32 adr + off
           /\ u32 adr + off + wd <= H0.
Proof.
  intros alloc H0 a p tree H Hinc. unfold static_tree_ok in H.
  destruct (tree_reading_c alloc a p tree) as [ws f | acc |] eqn:Ht; try discriminate H.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s0|] eqn:Es; [| discriminate H].
  destruct (acc_of f) as [[off wd]|] eqn:Eacc; [| discriminate H].
  destruct (addr_of f (pstk s0)) as [A|] eqn:Ea; [| discriminate H].
  destruct (const_addr A) as [c|] eqn:Ec; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hle].
  apply andb_prop in H. destruct H as [Hoff Hwd].
  apply Z.leb_le in Hoff. apply Z.leb_le in Hwd. apply Z.leb_le in Hle.
  exists f, off, wd.
  split; [unfold reading_fin; rewrite Ht; reflexivity |]. split; [exact Eacc |].
  unfold tree_reading_c in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (adequate_machine uo bo O true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
              ws f Hr (incb_nodup _ Hinc) Ef Eh Ht x Hx)
    as (sa & Hh & loc & stk & v & mv & gv & log & below & Hq & _ & Hs & _ & _ & _).
  destruct (static_ws_sound H0 ws f s0 off wd A c Es Eacc Ea Ec Hoff Hwd Hle
              (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo (cstk sa)
              loc stk v mv gv log Hq) as (adr & Hshape & Hlo & Hhi).
  exists adr. split.
  - apply (addr_at_app f (cstk x) below adr Hn). rewrite <- Hs. exact Hshape.
  - split; assumption.
Qed.

Print Assumptions static_tree_adequate.

(* Every listed access of one function: `(a, p)`, the byte the path starts
   at and the byte of the access. *)
Definition statics_tree_ok (alloc H0 : Z) (tree : list node) (cs : list (nat * nat)) : bool :=
  incb (poss tree) && forallb (fun c => static_tree_ok alloc H0 (fst c) (snd c) tree) cs.

(* ══ EXAMPLE ═══════════════════════════════════════════════════════════

   GuardThrough.v's module (function 9 takes one number and leaves one).

     i32.const 1000 ; local.set 1
     local.get 0 ; call 9 ; drop
     local.get 1 ; i32.load offset=16              (byte 12)

   The load is at 1016, a constant the local was given BEFORE the call. With
   the heap starting at 2000 the tree's reading places it; the window of
   bytes GuardStatic.v reads starts after the call and does not. *)
Definition ex_after_call : list Z :=
  [ 65; 232; 7; 33; 1; 32; 0; 16; 9; 26; 32; 1; 40; 2; 16; 26 ].

Definition ex_after_call_tree : list node :=
  match parse_body ex_sig9 (fun _ => None) (ex_after_call ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example the_load_after_the_call_is_placed :
  static_tree_ok 7 2000 0 12 ex_after_call_tree = true.
Proof. vm_compute. reflexivity. Qed.

Example and_no_window_of_bytes_places_it :
  static_ok 7 2000 [ 32; 1; 40; 2; 16 ] [ 26; 11 ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The heap starting at 1000: the load at 1016 is not below it. *)
Example not_below_a_heap_that_starts_lower :
  static_tree_ok 7 1000 0 12 ex_after_call_tree = false.
Proof. vm_compute. reflexivity. Qed.

(* A local the function assigns again after the call is no constant there:
   `... ; call 9 ; local.set 1 ; local.get 1 ; i32.load offset=16`. *)
Definition ex_reassigned : list Z :=
  [ 65; 232; 7; 33; 1; 32; 0; 16; 9; 33; 1; 32; 1; 40; 2; 16; 26 ].

Definition ex_reassigned_tree : list node :=
  match parse_body ex_sig9 (fun _ => None) (ex_reassigned ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example the_callee_s_answer_is_no_constant :
  static_tree_ok 7 2000 0 13 ex_reassigned_tree = false.
Proof. vm_compute. reflexivity. Qed.
