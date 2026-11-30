(* ══════════════════════════════════════════════════════════════════════
   GuardView.v — a value read from a counted global is not carried, without
   a share, into a call that may rebind that global.

   THE DEFECT THIS READS FOR. A module-level variable lives in a global that
   holds a share of its block. A plain read of it (`global.get g`) is a VIEW:
   the address, with no share of its own. If the function then calls
   something that assigns the variable, the block is released while the view
   is still on the operand stack or in a local, and what uses it next reads
   freed memory. The healthy shape takes a share first (a call of the rc_inc
   routine on the value), which ends the stretch this file looks at.

   WHAT IS COMPUTED, with no proposal from a script. The body is walked once.
   A STRETCH is the bytes since the last instruction that is a call (other
   than the allocator's), a `block`, `loop`, `if`, `else`, `end`, a branch,
   a `return` or an `unreachable`. At every call that may rebind `g` (a
   function listed in `reb`; an indirect call when `ind`), the stretch before
   it is run as GuardPath's `prun` runs a path, from a stack of unknowns, and
   the function is refused when a value on the stack (the call's own
   operands included) or a local the stretch assigned is what the stretch
   read from `g`, through constant offsets.

   WHO MAY REBIND `g` is a list the script proposes and `rebinders_closed`
   checks against every function body: a function that is not listed holds
   no `global.set g`, no call of a listed function, and no indirect call
   when the table holds a listed function.

   WHAT THIS DOES NOT SHOW. It reads one stretch: a view read before an
   earlier call, or before a block, and still held is not seen. A view that
   went through anything but a local and a constant offset is not seen. It
   has no theorem: `views_ok` is a computation over the bytes, and what it
   says is exactly the sentence above. That the bodies given are the
   module's functions, that `tbl` is what its element segments hold, and
   that an imported function assigns no global of the module, are read or
   assumed by the script.
   ══════════════════════════════════════════════════════════════════════ *)
From Stdlib Require Import ZArith List Lia Bool.
Import ListNotations.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire.
Open Scope Z_scope.

(* ── a view: what a `global.get` left, through constant offsets ── *)

Fixpoint view_of (t : ptm) : option Z :=
  match t with
  | XG _ g => Some g
  | XB BAdd32 a (XK _) => view_of a
  | XB BAdd32 (XK _) b => view_of b
  | _ => None
  end.

Definition is_view (g : Z) (t : ptm) : bool :=
  match view_of t with
  | Some g' => g' =? g
  | None => false
  end.

Definition clear (g : Z) (s : psym) : bool :=
  forallb (fun t => negb (is_view g t)) (pstk s)
  && forallb (fun xt => negb (is_view g (snd xt))) (penv s).

(* ── the run of a stretch ──

   `pdec` reads a path that ends in an access or a call; a stretch ends
   where the call in question starts, so a call of a function that is not
   the allocator is put after it for `pdec` to end in. The run starts on
   sixteen unknown values: a stretch may use what was pushed before it. *)
Definition stop_call (alloc : Z) : Z := if alloc =? 0 then 1 else 0.

Definition seeds : list ptm := map XJ (seq 0 16).

Definition run_before (alloc : Z) (w : list Z) : option psym :=
  match pdec alloc (S (length w + 2)) (w ++ [16; stop_call alloc]) [] [] with
  | Some (ws, FCall _) => prun ws (mkP [] seeds [] 16 O O [])
  | _ => None
  end.

(* A stretch the path rule cannot read, or one that uses more than sixteen
   values from below, is refused: nothing was learnt about it. *)
Definition clear_before (alloc g : Z) (w : list Z) : bool :=
  match run_before alloc w with
  | Some s => clear g s
  | None => false
  end.

(* ── the walk ── *)

Definition is_in (x : Z) (xs : list Z) : bool := existsb (Z.eqb x) xs.

(* The index a `call` / `return_call` / `global.set` carries. *)
Definition imm_of (r : list Z) : Z :=
  match uleb 5 r with
  | Some (c, _) => c
  | None => -1
  end.

Definition ends_stretch (alloc op imm : Z) : bool :=
  ((op =? 16) && negb (imm =? alloc))
  || (op =? 17) || (op =? 18) || (op =? 19)
  || (op =? 0) || (op =? 2) || (op =? 3) || (op =? 4) || (op =? 5) || (op =? 11)
  || (op =? 12) || (op =? 13) || (op =? 14) || (op =? 15).

Definition may_rebind (reb : list Z) (ind : bool) (op imm : Z) : bool :=
  (((op =? 16) || (op =? 18)) && is_in imm reb)
  || (((op =? 17) || (op =? 19)) && ind).

(* `start`: the body from the first byte of the current stretch; `bs`: the
   body from the instruction being read. *)
Fixpoint views_walk (fuel : nat) (alloc g : Z) (reb : list Z) (ind : bool)
                    (start bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => true
      | op :: r0 =>
          match step1x bs with
          | None => false
          | Some r =>
              let imm := imm_of r0 in
              (if may_rebind reb ind op imm
               then clear_before alloc g (firstn (length start - length bs) start)
               else true)
              && views_walk f alloc g reb ind (if ends_stretch alloc op imm then r else start) r
          end
      end
  end.

Definition views_ok (alloc g : Z) (reb : list Z) (ind : bool) (body : list Z) : bool :=
  views_walk (S (length body)) alloc g reb ind body body.

(* How many calls that may rebind `g` the walk met: a statement with none is
   true of any body, and the count says which statements judged something. *)
Fixpoint rebind_points (fuel : nat) (reb : list Z) (ind : bool) (bs : list Z) : nat :=
  match fuel with
  | O => O
  | S f =>
      match bs with
      | [] => O
      | op :: r0 =>
          match step1x bs with
          | None => O
          | Some r =>
              ((if may_rebind reb ind op (imm_of r0) then 1 else 0) + rebind_points f reb ind r)%nat
          end
      end
  end.

(* ── who may rebind `g` ── *)

Fixpoint quiet_walk (fuel : nat) (g : Z) (reb : list Z) (ind : bool) (bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => true
      | op :: r0 =>
          match step1x bs with
          | None => false
          | Some r =>
              let imm := imm_of r0 in
              negb ((op =? 36) && (imm =? g))
              && negb (may_rebind reb ind op imm)
              && quiet_walk f g reb ind r
          end
      end
  end.

Definition quiet (g : Z) (reb : list Z) (ind : bool) (body : list Z) : bool :=
  quiet_walk (S (length body)) g reb ind body.

(* Every function given is listed, or its body is quiet; and `ind` is set
   when the table holds a listed function. *)
Definition rebinders_closed (g : Z) (reb : list Z) (ind : bool) (tbl : list Z)
                            (fns : list (Z * list Z)) : bool :=
  (ind || negb (existsb (fun t => is_in t reb) tbl))
  && forallb (fun fb => is_in (fst fb) reb || quiet g reb ind (snd fb)) fns.

(* ══ EXAMPLES ═══════════════════════════════════════════════════════════
   Function 9 assigns global 7; function 5 is the allocator; function 6
   the rc_inc routine. *)

(* `global.get 7 ; local.set 11 ; call 9 ; local.get 11 ; i32.load 4 ; drop ;
   end`: the view is in local 11 when the rebinding call is made. *)
Example refuses_a_view_in_a_local :
  views_ok 5 7 [9] false [ 35; 7; 33; 11; 16; 9; 32; 11; 40; 2; 4; 26; 11 ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `global.get 7 ; call 9 ; drop ; drop ; end`: the view is on the stack
   under the call. *)
Example refuses_a_view_on_the_stack :
  views_ok 5 7 [9] false [ 35; 7; 16; 9; 26; 26; 11 ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `global.get 7 ; i32.const 12 ; i32.add ; call 9 ; ...`: through a
   constant offset. *)
Example refuses_a_view_at_an_offset :
  views_ok 5 7 [9] false [ 35; 7; 65; 12; 106; 16; 9; 26; 26; 11 ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The healthy shape: `global.get 7 ; local.tee 11 ; call 6 ; call 9 ; ...`:
   the share is taken, and the rc_inc call ends the stretch. *)
Example accepts_a_view_shared_first :
  views_ok 5 7 [9] false [ 35; 7; 34; 11; 16; 6; 16; 9; 32; 11; 40; 2; 4; 26; 11 ] = true.
Proof. vm_compute. reflexivity. Qed.

(* A call of a function that is not listed: the view may stay. *)
Example accepts_a_call_that_does_not_rebind :
  views_ok 5 7 [9] false [ 35; 7; 33; 11; 16; 8; 32; 11; 40; 2; 4; 26; 11 ] = true.
Proof. vm_compute. reflexivity. Qed.

(* Another global's view at a call that rebinds 7. *)
Example accepts_another_global :
  views_ok 5 7 [9] false [ 35; 3; 33; 11; 16; 9; 32; 11; 40; 2; 4; 26; 11 ] = true.
Proof. vm_compute. reflexivity. Qed.

(* A word LOADED through the global is not the view (it is not seen: see
   the head of this file). *)
Example does_not_see_a_loaded_word :
  views_ok 5 7 [9] false [ 35; 7; 40; 2; 12; 33; 11; 16; 9; 11 ] = true.
Proof. vm_compute. reflexivity. Qed.

(* An indirect call, when the table holds a function that may rebind:
   `global.get 7 ; i32.const 0 ; call_indirect 0 0`. *)
Example refuses_a_view_at_an_indirect_call :
  views_ok 5 7 [9] true [ 35; 7; 65; 0; 17; 0; 0; 26; 11 ] = false.
Proof. vm_compute. reflexivity. Qed.

Example accepts_an_indirect_call_of_a_quiet_table :
  views_ok 5 7 [9] false [ 35; 7; 65; 0; 17; 0; 0; 26; 11 ] = true.
Proof. vm_compute. reflexivity. Qed.

Example counts_the_rebinding_calls :
  rebind_points 20 [9] false [ 35; 7; 33; 11; 16; 9; 32; 11; 16; 8; 16; 9; 11 ] = 2%nat.
Proof. vm_compute. reflexivity. Qed.

(* Who may rebind: function 9 holds `global.set 7`; function 10 calls 9;
   function 8 does neither. *)
Example the_list_is_closed :
  rebinders_closed 7 [9; 10] false [8]
    [ (8, [ 32; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]); (10, [ 16; 9; 11 ]) ] = true.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_list_that_leaves_out_a_caller :
  rebinders_closed 7 [9] false [8]
    [ (8, [ 32; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]); (10, [ 16; 9; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_a_list_that_leaves_out_the_assignment :
  rebinders_closed 7 [] false [8]
    [ (8, [ 32; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The table holds function 9, so an indirect call may rebind: `ind` must be
   set, and a function with an indirect call must then be listed. *)
Example refuses_a_table_entry_left_out :
  rebinders_closed 7 [9] false [9]
    [ (8, [ 32; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example refuses_an_indirect_caller_left_out :
  rebinders_closed 7 [9] true [9]
    [ (8, [ 65; 0; 17; 0; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]) ] = false.
Proof. vm_compute. reflexivity. Qed.

Example accepts_an_indirect_caller_listed :
  rebinders_closed 7 [8; 9] true [9]
    [ (8, [ 65; 0; 17; 0; 0; 11 ]); (9, [ 65; 0; 36; 7; 11 ]) ] = true.
Proof. vm_compute. reflexivity. Qed.
