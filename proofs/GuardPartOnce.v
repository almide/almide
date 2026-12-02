(* Almide trust spine — every list of the routine files, the module's trees
   read ONCE.

   Each routine file's list (`prints_all`, `copies_all`, ..., `shashes_all`)
   has the kernel read the module's trees from its bytes
   (`module_trees wasm`) and compare candidates' trees with the tree its
   theorem is about. Asked one after another, the lists (there are more than
   thirty answers now) read the same module once each -- nearly all of what
   a statement costs.

   `all_of` is the twenty-one in one record, the trees read once and handed to
   each. The projections of it ARE the lists (`all_print`, ..., `all_shash`:
   by unfolding, no computation), so a row `true` in a field is a row `true`
   in that file's list and that file's `_sound` theorem applies as before.

   `a_kread` is not a list of a routine file: per function given, whether
   the kernel reads a tree for it at all (the control that gives an insert
   candidate's comparison a store prints it, to show the refusal is not for
   an unread body).

   `a_insstr` and `a_msetstr` are GuardPartInsStr.v's lists, asked of the
   insert routine's and the put's own candidates: `true` when the routine's
   list answers `true` AND the comparison's list answers `true` for that
   candidate's comparison.

   `a_msetheap` is GuardPartPutHeap.v's list, asked of the put's own
   candidates: `true` when the put's list answers `true` AND the candidate's
   allocator has the allocator's body and its release the free routine's
   (GuardPartAllocTree.v's `heap_parts`).

   `a_push8heap`, `a_resvheap`, `a_mnewheap` and `a_concatheap` are the same
   of the routine that adds an eight-byte value to a list, the one that
   makes room in a list (GuardPartGrowHeap.v), the one that makes an empty
   keyed table (GuardPartMNewHeap.v) and the one that joins two strings
   (GuardPartConcatHeap.v): the routine's own list AND the allocator's body
   (for the first two, also: the function the old list is given up with is
   the routine that takes one from a block's count, GuardPartDec.v, and the
   function THAT calls last is the free routine).

   `a_roomask` and `a_roomcount` are GuardPartRoomAsk.v's lists, asked of the
   functions that are candidates for the routine that makes an empty keyed
   table: whether every function of the module that calls the candidate
   passes it the room one of the two known heads computes, and how many
   functions call it with each head (and how many otherwise).

   `a_start` is GuardPartHeapStart.v's list, asked of the functions the
   candidates name as their allocator: whether the memory the module starts
   with is a heap in the invariant (`starts_ok`).

   `a_bodies` is two counts and no list: the bodies the code section holds,
   and the trees the kernel reads of them. Where the second is less, a body
   was not read -- and `module_trees` holds no tree for it, so every list
   here and every statement about "a function with a tree" passes it by.
   Where the two are EQUAL, every body the code section holds has a tree
   (`all_bodies_read`): an index the kernel has no tree for is then under
   the count the imports give or past the bodies -- no function the module
   defines. So for such a module "every function with a tree" is "every
   function the module defines", and the module's own execution
   (GuardPartModExec.v's `mfun`, which hands a call without a tree to the
   environment) hands the environment no function the module defines.

   `a_room` is a number per function named as an allocator, and no
   statement: the bytes from the frontier's start to the end of the memory
   the module starts with (GuardPartHeapStart.v's `rooms_at_start`).

   `a_inc` is GuardPartInc.v's `inc_shape`, asked of the functions that are
   candidates for the routine that takes a reference.

   `a_calls` is nine counts and no list (`calls_by`): the calls the module's
   trees hold, each place once, by WHAT IS CALLED -- a function with the
   allocator's body, with the body of the routine that gives a block up, with
   that of the routine that takes a reference, one of the five routines
   `true` in its heap list, a function that ONLY READS, ITS CALLS TOO
   (GuardPartLeaves.v's `tro`, eight rounds: no writing instruction of its
   own, and every call by index of such a function), a function without a
   tree, any other function, a function with the FREE routine's body, and
   (the ninth) a call THROUGH THE TABLE. The first five and the eighth are
   the calls GuardPartHeapWorld.v's chain has a step for. The seventh and the
   ninth are TRANSFERS: the function called is code of the module, and what
   it does is its own body's stores and calls, each counted at its own place
   (chains compose: GuardPartHeapWorld.v's `calls_trans`). The sixth is a
   call the chain says nothing of (an import -- the host's function -- or a
   body the kernel reads no tree for).

   `a_guard` is nine counts (GuardPartShareAsk.v's `guards_of`): the calls of
   the routines that keep room, of the pushes and of the puts, and how many
   of them lie under the question "is the block in this local at or above a
   global, and its count one" with nothing between that could undo it.

   `a_closed` is five counts (`closed_by`): the trees that are no routine's,
   those of them every leaf of which has a step (to a depth of eight calls:
   no store, copy, fill or frontier set of its own, no `memory.grow`, no call
   of a function without a tree or through the table, and each call of a kind
   the chain has a step for or of such a function again), the functions the
   module exports, those of them that are such trees, and those of them that
   are closed. The routines' steps have premises nothing here reads: the
   counts bound from above what the chain could follow leaf by leaf.

   `a_leaves` is seventeen counts and no list (`leaves_by`): THE LEAVES OF THE
   CODE. A tree is a routine's when one of the kernel's checks of a routine's
   body answers `true` for it (the allocator's, the free routine's, the two
   that give a block up and take a reference) or a heap list answers `true`
   for a row that names it (the routine, and the functions the row names as
   its allocator, its copy, its release, its insert, comparison, balancing
   and rotations: the calls of those are runs the routine's theorem follows).
   Of the trees that are NOT a routine's: the writing instructions
   (GuardPartLeaves.v's `writes`) by kind -- a `global.set` of a global that
   is not the frontier's (a step of the chain with no premise:
   GuardPartLeafSteps.v's `gset_step`), a store, `memory.copy` or
   `memory.fill`, a `global.set` of the frontier's global (the global a
   function with the allocator's body reads first) -- and the calls by what
   is called (the nine kinds of `a_calls`). Of the trees that are a
   routine's: the writing instructions by kind. GuardPartLeaves.v's
   `mfun_leaves` says a function does to memory and the globals what these
   leaves do, one after another.

   `a_reads` is three counts and no list (GuardPartReadOnly.v's
   `call_counts`): the trees that ONLY READ -- no store, no `global.set`, no
   call -- and, of all the calls by index the module's trees hold, those of
   such a tree. A call of one is a step of GuardPartHeapWorld.v's chain that
   changes nothing (`calls_reads_only`).

   `a_floor` is asked of pairs (a function that tests a floor, an allocator):
   whether THE FLOOR IS ONE NUMBER, AT OR UNDER THE BASE OF THE HEAP THE
   MODULE STARTS WITH. A row `true` asks three things. The named function
   is the allocator and the module's start is a heap in the invariant
   (GuardPartHeapStart.v's `start_ok` of it: `floor_row_start`). EVERY BODY
   THE CODE SECTION HOLDS WAS READ (the two counts of `a_bodies`, equal):
   "no body sets the global" is then said of every function the module
   defines, and not only of those the kernel has a tree for. And the first
   global the function's tree reads is set by no body of the module
   (GuardPartGloModule.v's `never_sets`) and starts as a constant between 0
   and the constant the allocator's frontier global starts as -- the heap's
   base, so every live block of a heap on that base is at or above the floor
   (`floor_row_live`). A row `true` gives
   GuardPartGloModule.v's `floor_fixed` of that global (`all_floor`), which
   is what GuardPartHeapWorld.v's `calls_push_static` and its fellows ask of
   a floor to read it of the globals a chain started with. `floor_row_drop`
   and `floor_row_inc` say it of the two routines that test a floor and do
   nothing under it: with such a row, the call on an address under the
   floor's CONSTANT is a step of the chain. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartStrEq GuardPartItoa
  GuardPartRot GuardPartSay GuardPartEval GuardPartRepos GuardPartBal GuardPartBalExec GuardPartIns GuardPartPush8
  GuardPartMSet GuardPartResv GuardPartFuel GuardPartCmp GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartHash GuardPartChars GuardPartSHash GuardPartMNew GuardPartInsStr GuardPartAllocTree GuardPartDec GuardPartPutHeap
  GuardPartGrowHeap GuardPartMNewHeap GuardPartConcatHeap GuardPartRoomAsk GuardPartHeapStart GuardPartInc
  GuardPartStrictGrow GuardPartGloModule GuardPartHeapDrop GuardPartHeapFree GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves
  GuardPartOwnShape GuardPartShareAsk GuardPartTrailRef.
Import ListNotations.
Open Scope Z_scope.

Record answers : Type := mkA {
  a_print : list (cand * bool);
  a_copy : list (Z * bool);
  a_concat : list (Z * Z * bool);
  a_streq : list (Z * Z * bool);
  a_itoa : list (Z * bool);
  a_rot : list (Z * Z * bool);
  a_say : list (Z * Z * bool);
  a_bal : list (Z * Z * Z * bool);
  a_ins : list (icand * bool);
  a_push8 : list (pcand8 * bool);
  a_mset : list (mcand * bool);
  a_resv : list (rcand * bool);
  a_cmp : list (Z * bool);
  a_hput : list (Z * bool);
  a_hget : list (Z * Z * bool);
  a_chars : list (Z * bool);
  a_shash : list (Z * bool);
  a_kread : list (Z * bool);
  a_mnew : list (ncand * bool);
  a_insstr : list (icand * bool);
  a_msetstr : list (mcand * bool);
  a_msetheap : list (mcand * bool);
  a_push8heap : list (pcand8 * bool);
  a_resvheap : list (rcand * bool);
  a_mnewheap : list (ncand * bool);
  a_concatheap : list (Z * Z * bool);
  a_roomask : list (Z * bool);
  a_roomcount : list (Z * (nat * nat * nat));
  a_start : list (Z * bool);
  a_bodies : nat * nat;
  a_room : list (Z * Z);
  a_inc : list (Z * bool);
  a_floor : list (Z * Z * bool);
  a_reads : nat * (nat * nat);
  a_calls : list nat;
  a_leaves : list nat;
  a_closed : list nat;
  a_guard : list nat
}.

Section Once.

(* The module's trees, read. *)
Variable MT : list (Z * list node).

Definition same_mt (t0 : list node) (g : Z) : bool :=
  (0 <=? g) && match tab MT g with Some t => tree_eqb t t0 | None => false end.

Definition prints_mt (cs : list cand) : list (cand * bool) := map (fun c => (c, prints_one MT c)) cs.

Definition copies_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, match tab MT f with Some t => tree_eqb t copy_tree | None => false end)) fs.

Definition concats_mt (fs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun fc => (fst fc, snd fc,
                  match tab MT (fst fc) with Some t => tree_eqb t (concat_tree (snd fc)) | None => false end)) fs.

Definition streqs_mt (fs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun fc => (fst fc, snd fc,
                  match tab MT (fst fc) with Some t => tree_eqb t (streq_tree (snd fc)) | None => false end)) fs.

Definition itoas_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, match tab MT f with Some t => tree_eqb t itoa_tree | None => false end)) fs.

Definition rots_mt (fs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun fa => (fst fa, snd fa,
                  ((snd fa =? 44) || (snd fa =? 40))
                  && match tab MT (fst fa) with
                     | Some t => tree_eqb t (rot_tree (snd fa) (84 - snd fa))
                     | None => false
                     end)) fs.

Definition says_mt (cs : list (Z * Z * Z * Z)) : list (Z * Z * bool) :=
  map (fun q => match q with
                | (f, c, fd, park) =>
                    (f, c, match tab MT f with Some t => tree_eqb t (say_tree c) | None => false end
                           && prints_one MT (c, fd, park))
                end) cs.

Definition bals_mt (fs : list (Z * Z * Z)) : list (Z * Z * Z * bool) :=
  map (fun c => (fst (fst c), snd (fst c), snd c,
                 same_upto MT (bal_tree (snd (fst c)) (snd c)) (fst (fst c))
                 && same_mt (rot_tree 44 40) (snd (fst c)) && same_mt (rot_tree 40 44) (snd c))) fs.

Definition inss_mt (cs : list icand) : list (icand * bool) :=
  map (fun c => match c with
                | (f, cmp, bal, ra, rb) =>
                    (c, same_upto MT (ins_tree cmp f bal) f && same_upto MT (bal_tree ra rb) bal
                        && same_mt (rot_tree 44 40) ra && same_mt (rot_tree 40 44) rb
                        && ((0 <=? cmp) && match tab MT cmp with Some t => quiet t | None => false end))
                end) cs.

Definition push8s_mt (cs : list pcand8) : list (pcand8 * bool) :=
  map (fun c => match c with
                | (f, al, cp, dc) => (c, same_mt (push8_tree al cp dc) f && same_mt copy_tree cp)
                end) cs.

Definition msets_mt (cs : list mcand) : list (mcand * bool) :=
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) =>
                    (c, same_upto MT (mset_tree al dc ins) f && same_upto MT (ins_tree cmp ins bal) ins
                        && same_upto MT (bal_tree ra rb) bal
                        && same_mt (rot_tree 44 40) ra && same_mt (rot_tree 40 44) rb
                        && ((0 <=? cmp) && match tab MT cmp with Some t => quiet t | None => false end))
                end) cs.

Definition resvs_mt (cs : list rcand) : list (rcand * bool) :=
  map (fun c => match c with
                | (f, al, cp, ex, dc, g) => (c, same_mt (resv_tree al cp ex dc g) f && same_mt copy_tree cp)
                end) cs.

Definition cmps_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t cmp_tree | None => false end)) fs.

Definition hputs_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t hput_tree | None => false end)) fs.

Definition hgets_mt (cs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun c => (fst c, snd c,
                 (0 <=? fst c) && match tab MT (fst c) with
                                  | Some t => tree_eqb t (hget_tree (snd c))
                                  | None => false
                                  end)) cs.

Definition chars_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t chars_tree | None => false end)) fs.

Definition shashes_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t sh_tree | None => false end)) fs.

Definition kreads_mt (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, match tab MT f with Some _ => true | None => false end)) fs.

Definition mnews_mt (cs : list ncand) : list (ncand * bool) :=
  map (fun c => match c with (f, al) => (c, same_upto MT (mnew_tree al) f) end) cs.

Definition inss_str_mt (cs : list icand) : list (icand * bool) :=
  map (fun c => match c with
                | (f, cmp, bal, ra, rb) => (c, one_b (inss_mt [c]) && one_b (cmps_mt [cmp]))
                end) cs.

Definition msets_str_mt (cs : list mcand) : list (mcand * bool) :=
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) => (c, one_b (msets_mt [c]) && one_b (cmps_mt [cmp]))
                end) cs.

Definition msets_heap_mt (cs : list mcand) : list (mcand * bool) :=
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) => (c, one_b (msets_mt [c]) && heap_parts MT al dc)
                end) cs.

Definition push8s_heap_mt (cs : list pcand8) : list (pcand8 * bool) :=
  map (fun c => match c with
                | (f, al, cp, dc) => (c, one_b (push8s_mt [c]) && alloc_shape MT al && dec_shape MT dc)
                end) cs.

Definition resvs_heap_mt (cs : list rcand) : list (rcand * bool) :=
  map (fun c => match c with
                | (f, al, cp, ex, dc, g) => (c, one_b (resvs_mt [c]) && alloc_shape MT al && dec_shape MT dc)
                end) cs.

Definition mnews_heap_mt (cs : list ncand) : list (ncand * bool) :=
  map (fun c => match c with
                | (f, al) => (c, one_b (mnews_mt [c]) && alloc_shape MT al)
                end) cs.

Definition concats_heap_mt (fs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun fc => (fst fc, snd fc, one_b (concats_mt [fc]) && alloc_shape MT (snd fc))) fs.

End Once.

(* The routine that takes a reference: GuardPartInc.v's check, per candidate. *)
Definition incs_of (MT : list (Z * list node)) (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, inc_shape MT f)) fs.

(* The bodies the module's code section holds: how many. *)
Definition bodies_of (wasm : list Z) : nat :=
  match module_sections wasm with
  | Some ss => match code_of ss with Some (_, es) => length es | None => O end
  | None => O
  end.

(* The floor function `f` tests, against allocator `al`'s frontier: the first
   global `f`'s tree reads is set by no body, and starts as a constant between
   0 and the constant the first global `al`'s tree reads starts as. *)
Definition floor_under_mt (MT : list (Z * list node)) (wasm : list Z) (f al : Z) : bool :=
  match tab MT f with
  | Some tf =>
      match tab MT al with
      | Some ta =>
          match first_gget tf with
          | Some gd =>
              match first_gget ta with
              | Some gl =>
                  never_sets MT gd
                  && match module_global wasm gd with
                     | Some v =>
                         match module_global wasm gl with
                         | Some h0 => (0 <=? v) && (v <=? h0)
                         | None => false
                         end
                     | None => false
                     end
              | None => false
              end
          | None => false
          end
      | None => false
      end
  | None => false
  end.

(* A row of the floor list: every body was read (`rd`, computed once a
   module), `al` is the allocator of a module that starts as a heap in the
   invariant, and the floor `f` tests is fixed at or under that heap's base. *)
Definition floor_ok_mt (MT : list (Z * list node)) (wasm : list Z) (rd : bool) (f al : Z) : bool :=
  rd && start_ok_mt MT wasm al && floor_under_mt MT wasm f al.

Definition floors_of (MT : list (Z * list node)) (wasm : list Z) (cs : list (Z * Z)) : list (Z * Z * bool) :=
  let rd := Nat.eqb (bodies_of wasm) (length MT) in
  map (fun c => (fst c, snd c, floor_ok_mt MT wasm rd (fst c) (snd c))) cs.

(* ── the calls, by what is called ── *)

(* The functions a heap list answers `true` for. *)
Definition trues_m (l : list (mcand * bool)) : list Z :=
  flat_map (fun r : mcand * bool => if snd r then [match fst r with (f, _, _, _, _, _, _, _) => f end] else []) l.
Definition trues_p (l : list (pcand8 * bool)) : list Z :=
  flat_map (fun r : pcand8 * bool => if snd r then [match fst r with (f, _, _, _) => f end] else []) l.
Definition trues_r (l : list (rcand * bool)) : list Z :=
  flat_map (fun r : rcand * bool => if snd r then [match fst r with (f, _, _, _, _, _) => f end] else []) l.
Definition trues_n (l : list (ncand * bool)) : list Z :=
  flat_map (fun r : ncand * bool => if snd r then [fst (fst r)] else []) l.
Definition trues_c (l : list (Z * Z * bool)) : list Z :=
  flat_map (fun r : Z * Z * bool => if snd r then [fst (fst r)] else []) l.

Definition bump (k : nat) (l : list nat) : list nat :=
  firstn k l ++ match skipn k l with x :: r => S x :: r | [] => [] end.

(* What a call by index calls: 0 a function with the allocator's body
   (GuardPartAllocTree.v's `alloc_shape`); 1 with the body of the routine that
   gives a block up (GuardPartDec.v's `dec_shape`); 2 with that of the routine
   that takes a reference (GuardPartInc.v's `inc_shape`); 3 one of the five
   routines over the allocator, `true` in its heap list; 4 a function that
   only reads, its calls too (GuardPartLeaves.v's `tro`: GuardPartReadOnly.v's
   `reads_only` trees are its first round); 5 a function without a
   tree (an import, or a body not read); 6 any other function; 7 a function
   with the free routine's body (GuardPartHeapFree.v's `free_shape`); 8 a call
   through the table (a callee under 0). *)
Definition callee_kind (MT : list (Z * list node)) (als dcs ics five ro frs : list Z) (c : Z) : nat :=
  if c <? 0 then 8%nat
  else match tab MT c with
       | None => 5%nat
       | Some _ =>
           if existsb (Z.eqb c) als then 0%nat
           else if existsb (Z.eqb c) dcs then 1%nat
           else if existsb (Z.eqb c) ics then 2%nat
           else if existsb (Z.eqb c) five then 3%nat
           else if existsb (Z.eqb c) ro then 4%nat
           else if existsb (Z.eqb c) frs then 7%nat
           else 6%nat
       end.

(* The calls the module's trees hold (GuardCalleeExec.v's `calls`: each place
   once), counted by kind: nine numbers. Each of the first five kinds and the
   eighth is a call GuardPartHeapWorld.v's chain has a step for (a step with
   premises of its own; `calls_tro` for the fifth -- no premise --, `CFFree`
   for the eighth). *)
Definition shapes (MT : list (Z * list node)) : list Z * list Z * list Z * list Z * list Z :=
  let fs := map fst MT in
  (filter (alloc_shape MT) fs, filter (dec_shape MT) fs, filter (inc_shape MT) fs, tro MT 8,
   filter (free_shape MT) fs).

Definition calls_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (five : list Z) : list nat :=
  match sh with
  | (als, dcs, ics, ro, frs) =>
      fold_left (fun acc ft =>
                   fold_left (fun a c => bump (callee_kind MT als dcs ics five ro frs (snd (fst (fst c)))) a)
                             (calls (snd ft)) acc)
                MT [O; O; O; O; O; O; O; O; O]
  end.

Definition calls_by (MT : list (Z * list node)) (five : list Z) : list nat :=
  calls_with MT (shapes MT) five.

(* The functions a heap list answers `true` for and the functions its row
   names as the routine's parts (its allocator, copy, release, insert,
   comparison, balancing, rotations). *)
Definition parts_m (l : list (mcand * bool)) : list Z :=
  flat_map (fun r : mcand * bool =>
              if snd r
              then match fst r with (f, al, dc, ins, cmp, bal, ra, rb) => [f; al; dc; ins; cmp; bal; ra; rb] end
              else []) l.
Definition parts_p (l : list (pcand8 * bool)) : list Z :=
  flat_map (fun r : pcand8 * bool =>
              if snd r then match fst r with (f, al, cp, dc) => [f; al; cp; dc] end else []) l.
Definition parts_r (l : list (rcand * bool)) : list Z :=
  flat_map (fun r : rcand * bool =>
              if snd r then match fst r with (f, al, cp, _, dc, _) => [f; al; cp; dc] end else []) l.
Definition parts_n (l : list (ncand * bool)) : list Z :=
  flat_map (fun r : ncand * bool => if snd r then [fst (fst r); snd (fst r)] else []) l.
Definition parts_c (l : list (Z * Z * bool)) : list Z :=
  flat_map (fun r : Z * Z * bool => if snd r then [fst (fst r); snd (fst r)] else []) l.

(* The globals the functions with the allocator's body read first: the
   frontier's. *)
Definition frontiers (MT : list (Z * list node)) (als : list Z) : list Z :=
  flat_map (fun al => match tab MT al with
                      | Some ta => match first_gget ta with Some g => [g] | None => [] end
                      | None => []
                      end) als.

(* A writing instruction's kind: 0 a `global.set` of a global that is not a
   frontier's, 1 a store, 2 `memory.copy` or `memory.fill`, 3 a `global.set`
   of a frontier's global. *)
Definition wkind (fgs : list Z) (i : plain) : nat :=
  match i with
  | QGSet g => if existsb (Z.eqb g) fgs then 3%nat else 0%nat
  | QStore _ _ => 1%nat
  | _ => 2%nat
  end.

(* THE LEAVES OF THE CODE: seventeen numbers. Of the trees that are no
   routine's (`parts`: the routines and their parts; and the trees with the
   allocator's, the free routine's, the releasing and the reference-taking
   routine's body): the writing instructions by kind (places 0 to 3) and the
   calls by what is called (places 8 to 16: the nine kinds of `calls_by`). Of
   the trees that are a routine's: the writing instructions by kind (places 4
   to 7). *)
Definition leaves_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (five parts : list Z) : list nat :=
  match sh with
  | (als, dcs, ics, ro, frs) =>
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let fgs := frontiers MT als in
      fold_left (fun acc ft =>
                   if existsb (Z.eqb (fst ft)) rts
                   then fold_left (fun a i => bump (4 + wkind fgs i) a) (writes (snd ft)) acc
                   else fold_left (fun a c => bump (8 + callee_kind MT als dcs ics five ro frs (snd (fst (fst c)))) a)
                                  (calls (snd ft))
                                  (fold_left (fun a i => bump (wkind fgs i) a) (writes (snd ft)) acc))
                MT [O; O; O; O; O; O; O; O; O; O; O; O; O; O; O; O; O]
  end.

Definition leaves_by (MT : list (Z * list node)) (five parts : list Z) : list nat :=
  leaves_with MT (shapes MT) five parts.

(* ── the functions every leaf of which has a step ── *)

(* What a tree asks of the functions it calls, when every OTHER leaf of it has
   a step: `Some l` when the tree asks no `memory.grow`, each of its writing
   instructions is a `global.set` of a global that is no frontier's
   (GuardPartLeafSteps.v's `gset_step`: a step without a premise), and each of
   its calls is of a kind the chain has a step for (kinds 0 to 4 and 7 of
   `callee_kind`) or of another function of the module (kind 6) -- `l` holds
   those. `None` otherwise: a store, a copy, a fill, a frontier set, a call of
   a function without a tree or through the table. *)
Definition clo_pre (MT : list (Z * list node)) (als dcs ics five ro frs fgs : list Z) (t : list node)
  : option (list Z) :=
  if negb (may_grow t) && forallb (fun i => Nat.eqb (wkind fgs i) 0) (writes t)
  then fold_left (fun acc c =>
                    match acc with
                    | None => None
                    | Some l =>
                        let x := snd (fst (fst c)) in
                        match callee_kind MT als dcs ics five ro frs x with
                        | 5%nat | 8%nat => None
                        | 6%nat => Some (x :: l)
                        | _ => Some l
                        end
                    end) (calls t) (Some [])
  else None.

(* One round: the functions whose other functions called are all of `C`. *)
Definition clo_round (pre : list (Z * option (list Z))) (C : list Z) : list Z :=
  flat_map (fun fp => match snd fp with
                      | Some l => if forallb (fun x => existsb (Z.eqb x) C) l then [fst fp] else []
                      | None => []
                      end) pre.

Fixpoint clo_upto (pre : list (Z * option (list Z))) (k : nat) : list Z :=
  match k with
  | O => []
  | S k' => clo_round pre (clo_upto pre k')
  end.

(* FIVE NUMBERS: the trees that are no routine's (the code: `leaves_with`'s
   reading); those of them EVERY LEAF OF WHICH HAS A STEP, to a depth of eight
   calls ("closed"); the functions the module exports, EACH ONCE (a function
   exported under two names is one); those of them that have
   a tree and are no routine; and those of them that are closed. THE STEPS OF
   THE ROUTINES HAVE PREMISES OF THEIR OWN (what a routine is handed is an
   object of the list, a block is live): nothing here reads them. So this
   counts the functions whose runs the chain could follow leaf by leaf with
   the steps it has -- an upper bound, under the depth, of the functions
   WITHOUT A STORE of which a theorem of that shape could speak; not functions
   whose runs are proved chains, and no bound on the functions that hold a
   store (`own_kinds` below counts those of GuardPartTrailWide.v's shape,
   at its place 19, of the same trees). *)
Definition closed_with (MT : list (Z * list node)) (wasm : list Z)
  (sh : list Z * list Z * list Z * list Z * list Z) (five parts : list Z) : list nat :=
  match sh with
  | (als, dcs, ics, ro, frs) =>
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let fgs := frontiers MT als in
      let code := filter (fun ft => negb (existsb (Z.eqb (fst ft)) rts)) MT in
      let pre := map (fun ft => (fst ft, clo_pre MT als dcs ics five ro frs fgs (snd ft))) code in
      let C := clo_upto pre 8 in
      let ex := nodup Z.eq_dec (match exported_fns wasm with Some l => l | None => [] end) in
      let exc := filter (fun x => existsb (fun ft => fst ft =? x) code) ex in
      [length code; length C; length ex; length exc; length (filter (fun x => existsb (Z.eqb x) C) exc)]
  end.

Definition closed_by (MT : list (Z * list node)) (wasm : list Z) (five parts : list Z) : list nat :=
  closed_with MT wasm (shapes MT) five parts.

(* ── the fifth rule's lists against the kinds of what is called ── *)

Definition src_par (r : src) : bool := match r with SParam _ => true | _ => false end.
Definition src_alc (r : src) : bool := match r with SFresh | SSized _ => true | _ => false end.
Definition src_con (r : src) : bool := match r with SConst _ => true | _ => false end.

(* ONE STORE, by what a statement of the fifth rule says of its address
   (`want`: the list the statement gives the function; `listed`: whether it
   lists the function at all). GuardPartOwnShape.v's `store_class`, its third
   class by the sources and its fourth by `listed`:
     0  the shape's store: sources that are all calls of the allocator with a
        constant size the store ends within, twelve bytes or more past;
     1  such sources, but LESS than twelve bytes past (a word of the head);
     2  listed, every source a parameter of the function;
     3  listed, every source a call of the allocator, but one of no constant
        size, or the store past the size asked;
     4  listed, every source a constant address;
     5  listed, sources of more than one of those kinds;
     6  listed WITHOUT a source (the model's run never comes to it);
     7  NOT LISTED, in a function the statement lists;
     8  in a function the statement does not list. *)
Definition store_cls (listed : bool) (want : list (Z * nat * list src)) (qi : nat * plain) : nat :=
  match store_class want qi with
  | 0%nat => 0%nat
  | 1%nat => 1%nat
  | 2%nat =>
      match flat_map (fun e => if (fst (fst e) =? Z.of_nat (fst qi)) && Nat.eqb (snd (fst e)) 1 then snd e else [])
                     want with
      | [] => 6%nat
      | srcs => if forallb src_par srcs then 2%nat
                else if forallb src_alc srcs then 3%nat
                else if forallb src_con srcs then 4%nat
                else 5%nat
      end
  | _ => if listed then 7%nat else 8%nat
  end.

(* THIRTY-ONE NUMBERS of a module's trees, the kinds `sh` (`shapes`), the
   five routines `five` and the routines' parts `parts`, the exports `ex`, and
   the allocator `al` and the lists `asks` of a statement of the fifth rule.
   "The code": the trees that are no routine's (`leaves_with`'s reading).
   `ro`: the functions that only read, to a depth of eight calls
   (GuardPartOwnShape.v's `reads_upto`).

   OF THE LISTED FUNCTIONS THAT HOLD A STORE (GuardPartOwnShape.v's
   `own_why`'s reading: the routines' own trees among them):
     0-2  those `fn_why` answers 9 for (a call of another function that is
          not of `ro`), by what those other functions are: all of them of the
          kinds 1, 2 and 7 of `callee_kind` (the bodies of the routine that
          gives a block up, of the one that takes a reference, of the free
          routine); all of those kinds or one of the five routines, one of
          the five among them; any other (a function of the code, or another
          function with the allocator's body);
     3-5  the same, of those the module exports.
   OF THE CODE:
     6-14  its stores, by `store_cls` (nine classes; their sum is the stores
           `leaves_with` counts at its place 1);
     15  its trees (`closed_with`'s first number);
     16  those that hold a store;   17  of them, the listed;
     18  of them, those of the shape `own_only`;   19  of the wider `own_wide`
         (with `ro`: the functions GuardPartTrailWide.v's theorem is about);
     20  the exported (each once: `closed_with`'s fourth number);
     21  of them, those that hold a store;   22  of those, the wider shape;
     23  `ro`;   24  the functions that only read by `sh` (GuardPartLeaves.v's
         `tro`: the two are written to agree; no lemma says so, the tools
         compare);
     25  those that hold a store and are of the wider shape when the functions
         it may call are `ro` AND the functions of the kinds 1, 2 and 7;
     26  the same with the five routines too;
     27-28  the same two, of the exported;
     29  the entries of the export section that name a function;
     30  the functions they name, each once (29 less 30: entries that name
         a function another entry names).
   Numbers 25 to 28 are AN UPPER BOUND of what a theorem that follows such
   calls could speak of: nothing is asked of WHAT the routines are handed.
   NO THEOREM IS ABOUT THE FUNCTIONS COUNTED UNDER 0 TO 5 AND 25 TO 28 (but
   those of 19). The wider shape is computed as GuardPartOwnShape.v's
   `wide_fast` (`own_wide_fast`: the same answer). A function listed twice is
   counted twice in 0 to 5. *)
Definition own_kinds_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (five parts ex : list Z) (al : Z) (asks : list ask) : list nat :=
  match sh, tab MT al with
  | (als, dcs, ics, ro0, frs), Some ta =>
      let ro := reads_upto MT 8 in
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let exd := nodup Z.eq_dec ex in
      let is_ex := fun f : Z => existsb (Z.eqb f) exd in
      let r1 := ro ++ dcs ++ ics ++ frs in
      let r2 := r1 ++ five in
      let in3 := fun k : nat => Nat.eqb k 1 || Nat.eqb k 2 || Nat.eqb k 7 in
      let ws := flat_map (fun a : ask =>
                            let f := fst (fst a) in
                            match tab MT f with
                            | Some tf =>
                                if negb (Nat.eqb (stores_in tf) 0) && Nat.eqb (fn_why MT ro al ta tf (snd a)) 9
                                then let ks := map (callee_kind MT als dcs ics five ro frs)
                                                   (filter (fun c => negb (existsb (Z.eqb c) ro)) (wide_others al tf)) in
                                     [(f, if forallb in3 ks then 0%nat
                                          else if forallb (fun k => in3 k || Nat.eqb k 3) ks then 1%nat
                                          else 2%nat)]
                                else []
                            | None => []
                            end) asks in
      let code := filter (fun ft => negb (existsb (Z.eqb (fst ft)) rts)) MT in
      let listed := fun f : Z => existsb (fun a : ask => fst (fst a) =? f) asks in
      let cls := flat_map (fun ft =>
                             let l := listed (fst ft) in
                             let want := want_for asks (fst ft) in
                             flat_map (fun qi => match snd qi with
                                                 | QStore _ _ => [store_cls l want qi]
                                                 | _ => []
                                                 end) (plains (snd ft))) code in
      (* a tree of the code that holds a store: (function, listed, the shape, the wider shape with `ro`,
         with `r1`, with `r2`) *)
      let cst := flat_map (fun ft =>
                             if Nat.eqb (stores_in (snd ft)) 0 then []
                             else let want := want_for asks (fst ft) in
                                  let b := match lone_gget ta with
                                           | Some g => wide_base al g ta (snd ft) want
                                           | None => false
                                           end in
                                  let os := wide_others al (snd ft) in
                                  [(fst ft, listed (fst ft), own_only al ta (snd ft) want,
                                    (wide_fast b os ro al, wide_fast b os r1 al, wide_fast b os r2 al))]) code in
      let cex := filter (fun ft => is_ex (fst ft)) code in
      let cxs := filter (fun x => is_ex (fst (fst (fst x)))) cst in
      let w0 := fun x : Z * bool * bool * (bool * bool * bool) => fst (fst (snd x)) in
      let w1 := fun x : Z * bool * bool * (bool * bool * bool) => snd (fst (snd x)) in
      let w2 := fun x : Z * bool * bool * (bool * bool * bool) => snd (snd x) in
      map (fun k => length (filter (fun w => Nat.eqb (snd w) k) ws)) (seq 0 3)
      ++ map (fun k => length (filter (fun w => Nat.eqb (snd w) k && is_ex (fst w)) ws)) (seq 0 3)
      ++ map (fun k => length (filter (Nat.eqb k) cls)) (seq 0 9)
      ++ [length code; length cst; length (filter (fun x => snd (fst (fst x))) cst);
          length (filter (fun x => snd (fst x)) cst); length (filter w0 cst);
          length cex; length cxs; length (filter w0 cxs);
          length ro; length ro0;
          length (filter w1 cst); length (filter w2 cst); length (filter w1 cxs); length (filter w2 cxs);
          length ex; length exd]
  | _, _ => []
  end.

(* A module of an allocator (5), a routine that gives a block up (20), one of
   the five routines (23), a function of the code that sets a global (30),
   and six more of the code: GuardPartOwnShape.v's `ex_own_only`'s tree (6);
   it with a call of 20 (7), of 23 (8), of 30 (9) after its store; one that
   stores twice into what it was handed, the statement listing the first
   store only (10); and one the statement does not list (11). Exported: 7
   (twice), 10 and 30. *)
Example ex_own_kinds :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let th := [NPlain 0 (QGet 0); NPlain 2 (QConst 7); NPlain 4 (QStore 54 12)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_kinds_with
    [(5, [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)]); (20, [NPlain 0 (QGSet 3)]); (23, [NPlain 0 (QGSet 4)]);
     (30, [NPlain 0 (QGSet 5)]); (6, tf); (7, tf ++ [NCall 14 20 0 0]); (8, tf ++ [NCall 14 23 0 0]);
     (9, tf ++ [NCall 14 30 0 0]);
     (10, th ++ [NPlain 6 (QGet 0); NPlain 8 (QConst 7); NPlain 10 (QStore 54 12)]); (11, th)]
    ([5], [20], [21], [], [22]) [23] [23; 5] [7; 7; 10; 30] 5
    [(6, 0%nat, w); (7, 0%nat, w); (8, 0%nat, w); (9, 0%nat, w); (10, 1%nat, [(4, 1%nat, [SParam 0])])]
  = [1; 1; 1; 1; 0; 0; 4; 0; 1; 0; 0; 0; 0; 1; 1; 7; 6; 5; 1; 1; 3; 2; 0; 0; 0; 2; 3; 1; 1; 4; 3]%nat.
Proof. vm_compute. reflexivity. Qed.

(* ── how far a rule that follows calls could reach ──

   The wider shape stops at a call of another function of the code. THE
   LARGEST SET OF TREES OF THE CODE THAT A RULE COULD FOLLOW SUCH CALLS WITHIN
   is computed here, at eight levels of what a tree may hold: a tree is of the
   set when what it holds is allowed at the level and every function it calls
   is the allocator, of `ok` (the functions that only read and the routines a
   step of the chain is for), a function without a tree, a call through the
   table, or ITSELF OF THE SET (a function that calls itself among them).
   Numbers the kernel computes; NOTHING IS PROVED OF THE TREES COUNTED (but of
   those of the wider shape, which are of the first level's set), and nothing
   is asked of WHAT a function is handed: an upper bound of what such a rule
   could speak of, and no rule. *)

(* THE RUNS THAT COME TO `unreachable`: in a list of nodes, the instructions
   that are no control and the calls that stand before an `unreachable` of the
   same list with nothing between but such instructions and calls. An
   execution that comes to one of them goes on, one after the other, to the
   `unreachable` (or stops before it): it does not end in a state. Read from
   the tree alone; no lemma here says so of the model's run.

   `unexit`: a tree's instructions that are no control and its calls
   (GuardWrites.v's `plains`, GuardCalleeExec.v's `calls`) WITHOUT those of
   such runs. The tree is walked once, from the end of each list. *)
Fixpoint unexit1 (n : node) : list (nat * plain) * list (nat * Z * nat * nat) :=
  let fix go (l : list node) : list (nat * plain) * list (nat * Z * nat * nat) * bool :=
    match l with
    | [] => ([], [], false)
    | m :: r =>
        let pr := go r in
        match m with
        | NUnreachable _ => (fst (fst pr), snd (fst pr), true)
        | NPlain q i => if snd pr then pr else ((q, i) :: fst (fst pr), snd (fst pr), false)
        | NCall q x np nr => if snd pr then pr else (fst (fst pr), (q, x, np, nr) :: snd (fst pr), false)
        | _ => let sub := unexit1 m in (fst sub ++ fst (fst pr), snd sub ++ snd (fst pr), false)
        end
    end in
  match n with
  | NBlock _ _ body => fst (go body)
  | NLoop _ _ body => fst (go body)
  | NIf _ _ _ thn els =>
      let a := fst (go thn) in
      let b := fst (go els) in
      (fst a ++ fst b, snd a ++ snd b)
  | _ => ([], [])
  end.

Definition unexit (t : list node) : list (nat * plain) * list (nat * Z * nat * nat) := unexit1 (NBlock 0 false t).

(* A tree with a run that comes to `unreachable` in a branch, and one that is
   such a run from its first instruction. *)
Example ex_unexit :
  unexit [NPlain 0 (QConst 1); NIf 2 false false [NPlain 4 (QConst 2); NCall 6 9 1 0; NUnreachable 8] [NCall 10 7 0 0];
        NCall 12 5 1 1]
  = ([(0%nat, QConst 1)], [(10%nat, 7, 0%nat, 0%nat); (12%nat, 5, 1%nat, 1%nat)])
  /\ unexit [NPlain 0 (QConst 1); NCall 2 9 1 0; NUnreachable 4; NPlain 6 (QConst 3)] = ([(6%nat, QConst 3)], []).
Proof. split; reflexivity. Qed.

(* A level: the classes of store (`store_cls`) a tree may hold; whether it
   may hold a copy, a fill or a call of a function without a tree; whether a
   call through the table; and whether the instructions of the runs that come
   to `unreachable` are left out of what is asked of it. *)
Definition reach_levels : list (list nat * bool * bool * bool) :=
  [([0], false, false, false); ([0], false, false, true); ([0; 4], false, false, true);
   ([0; 2], false, false, true); ([0; 2; 4], false, false, true); ([0; 1; 2; 3; 4; 5], false, false, true);
   ([0; 1; 2; 3; 4; 5], true, false, true); ([0; 1; 2; 3; 4; 5], true, true, true)]%nat.

(* What is read of one tree of the code, once (`dd`: without the instructions
   of the runs that come to `unreachable`): the function; the classes of its
   stores; whether it holds a copy, a fill or a call of a function without a
   tree; whether a call through the table; whether one of the things NO level
   allows (a `memory.grow`; a `global.set` of the first global the allocator's
   own list reads, or any when it reads none; the allocator called with other
   than one operand and one result; a call that leaves one result in the
   allocator's own tree; the allocator among `ok`); and the functions it calls
   that have a tree and are neither the allocator nor of `ok`. *)
Definition reach_one (MT : list (Z * list node)) (al : Z) (ta : list node) (ok : list Z) (asks : list ask)
  (dd : bool) (ft : Z * list node) : Z * list nat * (bool * bool * bool) * list Z :=
  let f := fst ft in
  let pc := if dd then unexit (snd ft) else (plains (snd ft), calls (snd ft)) in
  let ps := fst pc in
  let cs := snd pc in
  let want := want_for asks f in
  let l := existsb (fun a : ask => fst (fst a) =? f) asks in
  let cls := flat_map (fun qi => match snd qi with QStore _ _ => [store_cls l want qi] | _ => [] end) ps in
  let gs := flat_map (fun qi => match snd qi with QGSet g => [g] | _ => [] end) ps in
  let other := flat_map (fun c => if snd (fst (fst c)) =? al then [] else [snd (fst (fst c))]) cs in
  let treeless := fun c : Z => match tab MT c with None => true | Some _ => false end in
  let cf := existsb (fun qi => match snd qi with QCopy | QFill => true | _ => false end) ps
            || existsb (fun c => (0 <=? c) && treeless c) other in
  let tb := existsb (fun c => c <? 0) other in
  let nv := lone_grow (snd ft)
            || match lone_gget ta with
               | Some gl => existsb (Z.eqb gl) gs
               | None => match gs with [] => false | _ :: _ => true end
               end
            || negb (forallb (fun c => negb (snd (fst (fst c)) =? al) || (Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1))
                             cs)
            || negb (forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta))
            || existsb (Z.eqb al) ok in
  (f, cls, (cf, tb, nv),
   filter (fun c => (0 <=? c) && negb (treeless c) && negb (existsb (Z.eqb c) ok)) other).

Definition reach_local (allowed : list nat) (cfok tbok : bool) (p : Z * list nat * (bool * bool * bool) * list Z)
  : bool :=
  match p with
  | (_, cls, (cf, tb, nv), _) =>
      negb nv && forallb (fun k => existsb (Nat.eqb k) allowed) cls && (cfok || negb cf) && (tbok || negb tb)
  end.

(* The largest subset of `C` whose members call, of the functions asked of
   them, members only: a member with a callee outside is taken out, until none
   is (`fuel`: the length of the list is enough -- a round takes one out or
   is the last). *)
Fixpoint reach_gfp (C : list (Z * list nat * (bool * bool * bool) * list Z)) (fuel : nat)
  : list (Z * list nat * (bool * bool * bool) * list Z) :=
  match fuel with
  | O => C
  | S n =>
      let ids := map (fun p => fst (fst (fst p))) C in
      let C' := filter (fun p => forallb (fun c => existsb (Z.eqb c) ids) (snd p)) C in
      if Nat.eqb (length C') (length C) then C else reach_gfp C' n
  end.

(* THIRTY NUMBERS, of the trees of the code that hold a store (the readings
   of `own_kinds_with`: its places 16 and 21 are the first two here). AN UPPER
   BOUND OF WHAT: of the trees THAT HOLD A STORE a rule could speak of that
   follows calls into functions of the code and has, of where an address came
   from, the fifth rule's lists alone (GuardProv.v's; another rule, or an
   analysis beside it, is not counted). The bound itself is the last level's
   set and the trees of place 28 (kept out only by calls of functions that are
   not of the code): `own_reach2_with` counts that set at every level, and the
   trees of each set that hold no store.
      0  those trees;   1  of them, the exported;
      2-17  at each level of `reach_levels`, the trees of the level's set
            that hold a store (a store outside the runs that come to
            `unreachable`, at the levels that leave those out) and, of them,
            the exported. The levels: the shape's stores only; THE SAME
            WITHOUT THE RUNS THAT COME TO `unreachable` (so at every level
            after it); those and stores at constant addresses; the shape's
            and stores into what a parameter holds; the three; every store the
            statement lists with a source; that, and a copy, a fill or a call
            of a function without a tree; that, and a call through the table;
      18-19  of the first level, those that call no function of the code but
             of `ok` (what is allowed and nothing followed), and the exported;
      20-21  the same of the second level;
      22-24  those OUTSIDE the last level's set (of the trees that hold a
             store outside such runs), by what keeps them out: a store of its
             own that the statement does not list, or lists without a source
             (classes 6 to 8); no such store, but one of the things no level
             allows; neither -- a call of a function outside the set;
      25-27  the same three, of the exported;
      28-29  of 24 and of 27, those kept out ONLY by calls of functions that
             are not of the code (a routine's part called on its own, another
             function with the allocator's body): of the set when such calls
             are not asked about.
   A tree of the wider shape with the functions of `ok` as those it may call
   (`own_kinds_with`'s places 26 and 28) is among those of 18 and 19: the
   tools compare; no lemma here says so. *)
Definition own_reach_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (five parts ex : list Z) (al : Z) (asks : list ask) : list nat :=
  match sh, tab MT al with
  | (als, dcs, ics, ro0, frs), Some ta =>
      let ok := reads_upto MT 8 ++ dcs ++ ics ++ frs ++ five in
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let exd := nodup Z.eq_dec ex in
      let idf := fun p : Z * list nat * (bool * bool * bool) * list Z => fst (fst (fst p)) in
      let is_ex := fun p : Z * list nat * (bool * bool * bool) * list Z => existsb (Z.eqb (idf p)) exd in
      let holds := fun p : Z * list nat * (bool * bool * bool) * list Z =>
                     match snd (fst (fst p)) with [] => false | _ :: _ => true end in
      let hx := fun p : Z * list nat * (bool * bool * bool) * list Z => holds p && is_ex p in
      let code := filter (fun ft => negb (existsb (Z.eqb (fst ft)) rts)) MT in
      let pre0 := map (reach_one MT al ta ok asks false) code in
      let pre1 := map (reach_one MT al ta ok asks true) code in
      let set_of := fun lv : list nat * bool * bool * bool =>
                      match lv with
                      | (allowed, cfok, tbok, dd) =>
                          let pre := if dd then pre1 else pre0 in
                          reach_gfp (filter (reach_local allowed cfok tbok) pre) (length pre)
                      end in
      let sets := map set_of reach_levels in
      let direct := fun pre : list (Z * list nat * (bool * bool * bool) * list Z) =>
                      filter (fun p => reach_local [0%nat] false false p
                                       && match snd p with [] => true | _ :: _ => false end) pre in
      let top := map idf (last sets []) in
      let out := filter (fun p => holds p && negb (existsb (Z.eqb (idf p)) top)) pre1 in
      let wall := fun p : Z * list nat * (bool * bool * bool) * list Z =>
                    if existsb (fun k => (6 <=? k)%nat) (snd (fst (fst p))) then 0%nat
                    else if snd (snd (fst p)) then 1%nat else 2%nat in
      (* the last level's set when a call of a function that is not of the code is not asked about *)
      let ids := map fst code in
      let lax := map idf (reach_gfp (map (fun p => (fst p, filter (fun c => existsb (Z.eqb c) ids) (snd p)))
                                         (filter (reach_local [0; 1; 2; 3; 4; 5]%nat true true) pre1))
                                    (length pre1)) in
      let only := filter (fun p => Nat.eqb (wall p) 2 && existsb (Z.eqb (idf p)) lax) out in
      [length (filter holds pre0); length (filter hx pre0)]
      ++ flat_map (fun s => [length (filter holds s); length (filter hx s)]) sets
      ++ [length (filter holds (direct pre0)); length (filter hx (direct pre0));
          length (filter holds (direct pre1)); length (filter hx (direct pre1))]
      ++ map (fun k => length (filter (fun p => Nat.eqb (wall p) k) out)) (seq 0 3)
      ++ map (fun k => length (filter (fun p => Nat.eqb (wall p) k && is_ex p) out)) (seq 0 3)
      ++ [length only; length (filter is_ex only)]
  | _, _ => []
  end.

(* A module of an allocator (5), a routine that gives a block up (20), one of
   a routine's parts that is none of the routines a step is for (25), and
   thirteen trees of the code, each `ex_own_kinds`'s tree `tf` (a store into
   what the allocator left) with something more: nothing (6); a store into
   what it was handed, alone (12); a call of 12 (13); a store at a constant
   address, alone (14); calls of 14 and of 12 (15); a copy (16); a call
   through the table (17); a call of a function without a tree (18); a store
   the statement does not list (19); a `global.set` of the allocator's global
   (21); a call of 19 (22); a branch that calls a function without a tree
   and comes to `unreachable` (24); a call of the part 25 (26). Exported: 6,
   13 (twice), 15, 22, 24 and 26. *)
Example ex_own_reach :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_reach_with
    [(5, [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)]); (20, [NPlain 0 (QGSet 3)]); (25, [NPlain 0 (QGSet 4)]); (6, tf);
     (12, [NPlain 0 (QGet 0); NPlain 2 (QConst 7); NPlain 4 (QStore 54 12)]); (13, tf ++ [NCall 14 12 1 0]);
     (14, [NPlain 0 (QConst 200); NPlain 2 (QConst 7); NPlain 4 (QStore 54 0)]);
     (15, tf ++ [NCall 14 14 0 0; NCall 16 12 1 0]); (16, tf ++ [NPlain 14 QCopy]); (17, tf ++ [NCall 14 (-1) 1 0]);
     (18, tf ++ [NCall 14 99 0 0]); (19, tf ++ [NPlain 14 (QGet 0); NPlain 16 (QConst 7); NPlain 18 (QStore 54 12)]);
     (21, tf ++ [NPlain 14 (QGSet 0)]); (22, tf ++ [NCall 14 19 0 0]);
     (24, tf ++ [NIf 14 false false [NPlain 16 (QConst 1); NCall 18 99 1 0; NUnreachable 20] []]);
     (26, tf ++ [NCall 14 25 0 0])]
    ([5], [20], [], [], []) [] [5; 25] [6; 13; 15; 22; 13; 24; 26] 5
    [(6, 0%nat, w); (12, 1%nat, [(4, 1%nat, [SParam 0])]); (13, 0%nat, w); (14, 0%nat, [(4, 1%nat, [SConst 200])]);
     (15, 0%nat, w); (16, 0%nat, w); (17, 0%nat, w); (18, 0%nat, w); (19, 0%nat, w); (21, 0%nat, w); (22, 0%nat, w);
     (24, 0%nat, w); (26, 0%nat, w)]
  = [13; 6; 1; 1; 2; 2; 3; 2; 4; 3; 6; 4; 6; 4; 8; 4; 9; 4; 1; 1; 2; 2; 1; 1; 2; 0; 0; 2; 1; 1]%nat.
Proof. vm_compute. reflexivity. Qed.

(* ── the same reach, counted again ──

   `own_reach_with` counts, of a level's set, the trees that hold a store; says
   of the first two levels only what is allowed when no call is followed; and
   leaves outside its last level the trees kept out only by calls of functions
   that are not of the code. Here, AT EACH OF THE EIGHT LEVELS, twelve numbers:
     0-3   the level's set: its trees, the exported of them, those that hold a
           store (outside the runs that come to `unreachable`, at the levels
           that leave those out), the exported of those;
     4-7   the same four of THE SET WHEN A CALL OF A FUNCTION THAT IS NOT OF THE
           CODE IS NOT ASKED ABOUT (a routine's part called on its own, another
           function with the allocator's body). At the last level this is the
           largest set of trees of the code a rule could speak of that follows
           calls and has, of where an address came from, THE FIFTH RULE'S LISTS
           ALONE (nothing is asked of what a function is handed; another rule,
           or an analysis beside the fifth rule's, is not counted);
     8-11  the same four of the trees the level allows that call no function of
           the code but of `ok`: NOTHING FOLLOWED.
   Then seven numbers:
     96-97   the trees of the code the statement lists that hold a store and are
             of the wider shape WHEN THE RUNS THAT COME TO `unreachable` ARE
             LEFT OUT (`wide_pc` of `unexit`), and the exported of them;
     98-102  the stores of the listed trees of the code whose listed sources
             are all parameters, by offset: 0, 4, 8, twelve or more, another.
   Numbers the kernel computes; NOTHING IS PROVED OF THEM. *)
Definition wide_pc (al gl : Z) (ro : list Z) (ta tf : list node) (want : list (Z * nat * list src))
  (pc : list (nat * plain) * list (nat * Z * nat * nat)) : bool :=
  negb (lone_grow tf)
  && forallb (fun qi => match snd qi with
                        | QGSet g => negb (g =? gl)
                        | _ => own_store want qi
                        end) (fst pc)
  && forallb (fun c => if snd (fst (fst c)) =? al
                       then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                       else (0 <=? snd (fst (fst c))) && existsb (Z.eqb (snd (fst (fst c)))) ro
                            && negb (existsb (fun c' => Nat.eqb (fst (fst (fst c'))) (fst (fst (fst c)))
                                                        && (snd (fst (fst c')) =? al)) (snd pc)))
             (snd pc)
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)
  && negb (existsb (Z.eqb al) ro).

(* of a tree's own instructions and calls it is the wider shape *)
Lemma wide_pc_own : forall al gl ro ta tf want,
  wide_pc al gl ro ta tf want (plains tf, calls tf) = own_wide al gl ro ta tf want.
Proof. reflexivity. Qed.

Definition par_ofs (want : list (Z * nat * list src)) (ps : list (nat * plain)) : list nat :=
  flat_map (fun qi => match snd qi with
                      | QStore _ ofs =>
                          if existsb (fun e => (fst (fst e) =? Z.of_nat (fst qi)) && Nat.eqb (snd (fst e)) 1
                                               && match snd e with [] => false | _ :: _ => true end
                                               && forallb src_par (snd e)) want
                          then [if ofs =? 0 then 0%nat else if ofs =? 4 then 1%nat else if ofs =? 8 then 2%nat
                                else if 12 <=? ofs then 3%nat else 4%nat]
                          else []
                      | _ => []
                      end) ps.

Definition own_reach2_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (five parts ex : list Z) (al : Z) (asks : list ask) : list nat :=
  match sh, tab MT al with
  | (als, dcs, ics, ro0, frs), Some ta =>
      let ro := reads_upto MT 8 in
      let ok := ro ++ dcs ++ ics ++ frs ++ five in
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let exd := nodup Z.eq_dec ex in
      let idf := fun p : Z * list nat * (bool * bool * bool) * list Z => fst (fst (fst p)) in
      let is_ex := fun p : Z * list nat * (bool * bool * bool) * list Z => existsb (Z.eqb (idf p)) exd in
      let holds := fun p : Z * list nat * (bool * bool * bool) * list Z =>
                     match snd (fst (fst p)) with [] => false | _ :: _ => true end in
      let cnt := fun s : list (Z * list nat * (bool * bool * bool) * list Z) =>
                   [length s; length (filter is_ex s); length (filter holds s);
                    length (filter (fun p => holds p && is_ex p) s)] in
      let code := filter (fun ft => negb (existsb (Z.eqb (fst ft)) rts)) MT in
      let ids := map fst code in
      let pre0 := map (reach_one MT al ta ok asks false) code in
      let pre1 := map (reach_one MT al ta ok asks true) code in
      let per := fun lv : list nat * bool * bool * bool =>
                   match lv with
                   | (allowed, cfok, tbok, dd) =>
                       let pre := if dd then pre1 else pre0 in
                       let loc := filter (reach_local allowed cfok tbok) pre in
                       cnt (reach_gfp loc (length pre))
                       ++ cnt (reach_gfp (map (fun p => (fst p, filter (fun c => existsb (Z.eqb c) ids) (snd p))) loc)
                                         (length pre))
                       ++ cnt (filter (fun p => match snd p with [] => true | _ :: _ => false end) loc)
                   end in
      let listed := flat_map (fun a : ask =>
                                let g := fst (fst a) in
                                match tab MT g with
                                | Some tf => if negb (Nat.eqb (stores_in tf) 0) && negb (existsb (Z.eqb g) rts)
                                             then [(g, tf, snd a)] else []
                                | None => []
                                end) asks in
      let wides := match lone_gget ta with
                   | Some gl => filter (fun x => wide_pc al gl ro ta (snd (fst x)) (snd x) (unexit (snd (fst x)))) listed
                   | None => []
                   end in
      let os := flat_map (fun x => par_ofs (snd x) (plains (snd (fst x)))) listed in
      flat_map per reach_levels
      ++ [length wides; length (filter (fun x => existsb (Z.eqb (fst (fst x))) exd) wides)]
      ++ map (fun k => length (filter (Nat.eqb k) os)) (seq 0 5)
  | _, _ => []
  end.

(* `ex_own_reach`'s module: at the last level the set is nine trees (four exported) and ten (five) when the call
   of the part 25 is not asked about -- tree 26; without the runs that come to `unreachable` the trees 6 and 24
   are of the wider shape; one store (tree 12's) is at what a parameter held, twelve bytes past. *)
Example ex_own_reach2 :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_reach2_with
    [(5, [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)]); (20, [NPlain 0 (QGSet 3)]); (25, [NPlain 0 (QGSet 4)]); (6, tf);
     (12, [NPlain 0 (QGet 0); NPlain 2 (QConst 7); NPlain 4 (QStore 54 12)]); (13, tf ++ [NCall 14 12 1 0]);
     (14, [NPlain 0 (QConst 200); NPlain 2 (QConst 7); NPlain 4 (QStore 54 0)]);
     (15, tf ++ [NCall 14 14 0 0; NCall 16 12 1 0]); (16, tf ++ [NPlain 14 QCopy]); (17, tf ++ [NCall 14 (-1) 1 0]);
     (18, tf ++ [NCall 14 99 0 0]); (19, tf ++ [NPlain 14 (QGet 0); NPlain 16 (QConst 7); NPlain 18 (QStore 54 12)]);
     (21, tf ++ [NPlain 14 (QGSet 0)]); (22, tf ++ [NCall 14 19 0 0]);
     (24, tf ++ [NIf 14 false false [NPlain 16 (QConst 1); NCall 18 99 1 0; NUnreachable 20] []]);
     (26, tf ++ [NCall 14 25 0 0])]
    ([5], [20], [], [], []) [] [5; 25] [6; 13; 15; 22; 13; 24; 26] 5
    [(6, 0%nat, w); (12, 1%nat, [(4, 1%nat, [SParam 0])]); (13, 0%nat, w); (14, 0%nat, [(4, 1%nat, [SConst 200])]);
     (15, 0%nat, w); (16, 0%nat, w); (17, 0%nat, w); (18, 0%nat, w); (19, 0%nat, w); (21, 0%nat, w); (22, 0%nat, w);
     (24, 0%nat, w); (26, 0%nat, w)]
  = [1; 1; 1; 1; 2; 2; 2; 2; 1; 1; 1; 1;  2; 2; 2; 2; 3; 3; 3; 3; 2; 2; 2; 2;  3; 2; 3; 2; 4; 3; 4; 3; 3; 2; 3; 2;
     4; 3; 4; 3; 5; 4; 5; 4; 3; 2; 3; 2;  6; 4; 6; 4; 7; 5; 7; 5; 4; 2; 4; 2;  6; 4; 6; 4; 7; 5; 7; 5; 4; 2; 4; 2;
     8; 4; 8; 4; 9; 5; 9; 5; 6; 2; 6; 2;  9; 4; 9; 4; 10; 5; 10; 5; 7; 2; 7; 2;  2; 2;  0; 0; 0; 1; 0]%nat.
Proof. vm_compute. reflexivity. Qed.

(* ── what the routines are handed ──

   A tree that is of the wider shape only when the bodies of the routines that
   take a reference, give a block up or free may be called too (the trees of
   `own_kinds_with`'s place 25 that are not of its place 19): WHAT DOES IT HAND
   THOSE BODIES? The fifth rule's own analysis (GuardProv.v's `an1`, with the
   summaries `Sm` and the loop bound `K` of the module's statement) is run over
   the tree once more, writing down at each call what it knows of the
   operands (`note_args`); the operand on top at a call of such a body is then
   one of seven classes (`arg_class`):
     0  every source a call of the allocator (a block the function allocated);
     1  every source a parameter of the function;
     2  every source a constant;
     3  sources of more than one of those kinds;
     4  no source (the analysis never comes to the call);
     5  NOT KNOWN (read from memory, computed, a global, another function's
        answer);
     6  no fact at that call (a call without an operand).
   Numbers the kernel computes; NOTHING IS PROVED OF THEM (the analysis is the
   fifth rule's, but no statement here says its facts hold at a call: the
   rule's own statement is of loads and stores). *)
Definition note_args (n : node) (a : ast) : option (list fact) :=
  Some (match n with
        | NCall q _ np _ => map (fun k => (q, k, nth k (astk a) None)) (seq 0 np)
        | _ => []
        end).

Definition arg_class (v : aval) : nat :=
  match v with
  | None => 5%nat
  | Some [] => 4%nat
  | Some l => if forallb src_alc l then 0%nat
              else if forallb src_par l then 1%nat
              else if forallb src_con l then 2%nat
              else 3%nat
  end.

(* THIRTY-TWO NUMBERS:
      0  the trees of the code that hold a store and are of the wider shape
         with the three bodies allowed and not without (`own_kinds_with`'s
         place 25 less its place 19);   1  of them, the exported (27 less 22);
      2-8   their calls of a body that TAKES A REFERENCE, by the class of the
            operand on top;
      9-15  their calls of a body that GIVES A BLOCK UP, the same;
      16-22 their calls of a body of the free routine, the same;
      23  the trees among them the analysis does not go through (their calls
          are in none of the counts above);
      24-25  the trees whose every such operand is of class 0 (a block the
             function allocated), and the exported;
      26-27  of class 0 or 2;   28-29  of class 0, 1 or 2;
      30-31  the trees among them of THE SHAPE A THEOREM IS ABOUT
             (GuardPartTrailRef.v's `own_ref`, with the functions that have
             the body that takes a reference, and the list `ref_args` reads
             off the analysis -- which the analysis is then asked to go
             through with, `targs_ok`): the functions `own_ref_chain` speaks
             of, under its condition on the state they are entered in; and
             the exported. *)
Definition own_args_with (MT : list (Z * list node)) (sh : list Z * list Z * list Z * list Z * list Z)
  (parts ex : list Z) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) : list nat :=
  match sh, tab MT al with
  | (als, dcs, ics, ro0, frs), Some ta =>
      let ro := reads_upto MT 8 in
      let r1 := ro ++ dcs ++ ics ++ frs in
      let rts := als ++ dcs ++ ics ++ frs ++ parts in
      let exd := nodup Z.eq_dec ex in
      let body := fun c : Z => if existsb (Z.eqb c) ics then 0%nat
                               else if existsb (Z.eqb c) dcs then 1%nat
                               else if existsb (Z.eqb c) frs then 2%nat else 3%nat in
      let rows := flat_map (fun ft =>
                    let f := fst ft in
                    let tf := snd ft in
                    if Nat.eqb (stores_in tf) 0 then []
                    else match lone_gget ta, List.find (fun a : ask => fst (fst a) =? f) asks with
                         | Some g, Some a =>
                             let b := wide_base al g ta tf (snd a) in
                             let os := wide_others al tf in
                             if wide_fast b os r1 al && negb (wide_fast b os ro al)
                             then [(existsb (Z.eqb f) exd,
                                    match seqa (an1 al (sm_of Sm) K note_args) tf (init (snd (fst a))) with
                                    | Some (_, _, _, fs) =>
                                        let argw := ref_args ics tf fs in
                                        Some (own_ref al g ro ics ta tf (snd a) argw
                                              && targs_ok (tab MT) al K Sm f (snd (fst a)) argw,
                                              flat_map (fun c =>
                                                let k := body (snd (fst (fst c))) in
                                                if Nat.eqb k 3 then []
                                                else [(k, match List.find (fun x : fact =>
                                                                             Nat.eqb (fst (fst x)) (fst (fst (fst c)))
                                                                             && Nat.eqb (snd (fst x)) 0) fs with
                                                          | Some x => arg_class (snd x)
                                                          | None => 6%nat
                                                          end)]) (calls tf))
                                    | None => None
                                    end)]
                             else []
                         | _, _ => []
                         end) (filter (fun ft => negb (existsb (Z.eqb (fst ft)) rts)) MT) in
      let good := flat_map (fun r : bool * option (bool * list (nat * nat)) =>
                              match snd r with Some l => [(fst r, snd l)] | None => [] end) rows in
      let refs := flat_map (fun r : bool * option (bool * list (nat * nat)) =>
                              match snd r with Some l => if fst l then [fst r] else [] | None => [] end) rows in
      let cs := flat_map snd good in
      let allin := fun (okc : list nat) (x : bool * list (nat * nat)) =>
                     forallb (fun kc => existsb (Nat.eqb (snd kc)) okc) (snd x) in
      [length rows; length (filter fst rows)]
      ++ flat_map (fun k => map (fun c => length (filter (fun kc => Nat.eqb (fst kc) k && Nat.eqb (snd kc) c) cs))
                                (seq 0 7)) (seq 0 3)
      ++ [(length rows - length good)%nat]
      ++ flat_map (fun okc => [length (filter (allin okc) good); length (filter (fun x => fst x && allin okc x) good)])
                  [[0]; [0; 2]; [0; 1; 2]]%nat
      ++ [length refs; length (filter (fun x : bool => x) refs)]
  | _, _ => []
  end.

(* A module of an allocator (5), a body that gives a block up (20), one that
   takes a reference (21), and five trees of the code, each with a store into
   what the allocator left and a call more: of 21 on that block (6); of 20 on
   its parameter (7); of 21 on a constant (8); of 20 on a global's value (9);
   of 21 on its parameter (10: the shape `own_ref`). Exported: 7, 9 and 10. *)
Example ex_own_args :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let tg := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 1); NPlain 6 (QGet 1); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_args_with
    [(5, [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)]); (20, [NPlain 0 (QGSet 3)]); (21, [NPlain 0 (QGSet 4)]);
     (6, tf ++ [NPlain 14 (QGet 0); NCall 16 21 1 0]); (7, tg ++ [NPlain 14 (QGet 0); NCall 16 20 1 0]);
     (8, tf ++ [NPlain 14 (QConst 300); NCall 16 21 1 0]); (9, tf ++ [NPlain 14 (QGGet 3); NCall 16 20 1 0]);
     (10, tg ++ [NPlain 14 (QGet 0); NCall 16 21 1 0])]
    ([5], [20], [21], [], []) [5] [7; 9; 10] 5 1 []
    [(6, 0%nat, w); (7, 1%nat, w); (8, 0%nat, w); (9, 0%nat, w); (10, 1%nat, w)]
  = [5; 3; 1; 1; 1; 0; 0; 0; 0; 0; 1; 0; 0; 0; 1; 0; 0; 0; 0; 0; 0; 0; 0; 0; 1; 0; 2; 0; 4; 2; 1; 1]%nat.
Proof. vm_compute. reflexivity. Qed.

Lemma bump_len : forall k l, length (bump k l) = length l.
Proof.
  intros k l. unfold bump. rewrite length_app.
  rewrite <- (firstn_skipn k l) at 3. rewrite length_app.
  destruct (skipn k l); reflexivity.
Qed.

(* What is asked of a module: each routine's candidates, and the functions
   to say "read" or "not read" of. *)
Record asked : Type := mkQ {
  q_print : list cand;
  q_copy : list Z;
  q_concat : list (Z * Z);
  q_streq : list (Z * Z);
  q_itoa : list Z;
  q_rot : list (Z * Z);
  q_say : list (Z * Z * Z * Z);
  q_bal : list (Z * Z * Z);
  q_ins : list icand;
  q_push8 : list pcand8;
  q_mset : list mcand;
  q_resv : list rcand;
  q_cmp : list Z;
  q_hput : list Z;
  q_hget : list (Z * Z);
  q_chars : list Z;
  q_shash : list Z;
  q_kread : list Z;
  q_mnew : list ncand;
  q_alloc : list Z;
  q_inc : list Z;
  q_floor : list (Z * Z)
}.

Definition all_of (wasm : list Z) (q : asked) : answers :=
  let MT := module_trees wasm in
  let hm := msets_heap_mt MT (q_mset q) in
  let hp := push8s_heap_mt MT (q_push8 q) in
  let hr := resvs_heap_mt MT (q_resv q) in
  let hn := mnews_heap_mt MT (q_mnew q) in
  let hc := concats_heap_mt MT (q_concat q) in
  let sh := shapes MT in
  let five := trues_m hm ++ trues_p hp ++ trues_r hr ++ trues_n hn ++ trues_c hc in
  mkA (prints_mt MT (q_print q)) (copies_mt MT (q_copy q)) (concats_mt MT (q_concat q)) (streqs_mt MT (q_streq q))
      (itoas_mt MT (q_itoa q)) (rots_mt MT (q_rot q)) (says_mt MT (q_say q)) (bals_mt MT (q_bal q))
      (inss_mt MT (q_ins q)) (push8s_mt MT (q_push8 q)) (msets_mt MT (q_mset q)) (resvs_mt MT (q_resv q))
      (cmps_mt MT (q_cmp q)) (hputs_mt MT (q_hput q)) (hgets_mt MT (q_hget q)) (chars_mt MT (q_chars q))
      (shashes_mt MT (q_shash q)) (kreads_mt MT (q_kread q)) (mnews_mt MT (q_mnew q))
      (inss_str_mt MT (q_ins q)) (msets_str_mt MT (q_mset q)) hm
      hp hr hn
      hc (rooms_of MT (map fst (q_mnew q))) (counts_of MT (map fst (q_mnew q)))
      (starts_of MT wasm (q_alloc q)) (bodies_of wasm, length MT) (rooms_at_start MT wasm (q_alloc q))
      (incs_of MT (q_inc q)) (floors_of MT wasm (q_floor q)) (call_counts MT)
      (calls_with MT sh five)
      (leaves_with MT sh five (parts_m hm ++ parts_p hp ++ parts_r hr ++ parts_n hn ++ parts_c hc))
      (closed_with MT wasm sh five (parts_m hm ++ parts_p hp ++ parts_r hr ++ parts_n hn ++ parts_c hc))
      (guards_of MT (trues_r hr) ++ guards_of MT (trues_p hp) ++ guards_of MT (trues_m hm)).

(* The five routines the answers say `true` of and their parts: `all_of`'s
   own `five` and `parts`. *)
Definition fives_of (a : answers) : list Z :=
  trues_m (a_msetheap a) ++ trues_p (a_push8heap a) ++ trues_r (a_resvheap a) ++ trues_n (a_mnewheap a)
  ++ trues_c (a_concatheap a).
Definition parts_of (a : answers) : list Z :=
  parts_m (a_msetheap a) ++ parts_p (a_push8heap a) ++ parts_r (a_resvheap a) ++ parts_n (a_mnewheap a)
  ++ parts_c (a_concatheap a).

(* `own_kinds_with` of a module, with the kinds the kernel reads from its
   trees and the five routines of the answers `a` (those of `all_of`: the
   statement that asks this asks it of its own answers). *)
Definition own_kinds (wasm : list Z) (a : answers) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  own_kinds_with MT (shapes MT) (fives_of a) (parts_of a)
                 (match exported_fns wasm with Some l => l | None => [] end) al asks.

(* The same with the five routines and their parts HANDED IN (a tool's
   candidates, not the kernel's answers: for a preview). *)
Definition own_kinds_given (wasm : list Z) (five parts : list Z) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  own_kinds_with MT (shapes MT) five parts (match exported_fns wasm with Some l => l | None => [] end) al asks.

(* `own_reach_with` of a module, the two ways `own_kinds_with` is asked. *)
Definition own_reach (wasm : list Z) (a : answers) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  own_reach_with MT (shapes MT) (fives_of a) (parts_of a)
                 (match exported_fns wasm with Some l => l | None => [] end) al asks.

Definition own_reach_given (wasm : list Z) (five parts : list Z) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  own_reach_with MT (shapes MT) five parts (match exported_fns wasm with Some l => l | None => [] end) al asks.

(* THE TWO COLUMNS OF A MODULE, ITS TREES AND ITS KINDS READ ONCE: what a
   statement asks, so that the kernel reads the module's trees and their
   kinds once for the two. `own_both_kinds` and `own_both_reach`: its halves
   are `own_kinds` and `own_reach` (and the same of the handed-in form). *)
Definition own_both_given (wasm : list Z) (five parts : list Z) (al : Z) (asks : list ask) : list nat * list nat :=
  let MT := module_trees wasm in
  let sh := shapes MT in
  let ex := match exported_fns wasm with Some l => l | None => [] end in
  (own_kinds_with MT sh five parts ex al asks, own_reach_with MT sh five parts ex al asks).

Definition own_both (wasm : list Z) (a : answers) (al : Z) (asks : list ask) : list nat * list nat :=
  own_both_given wasm (fives_of a) (parts_of a) al asks.

Lemma own_both_kinds : forall wasm a al asks, fst (own_both wasm a al asks) = own_kinds wasm a al asks.
Proof. reflexivity. Qed.

Lemma own_both_reach : forall wasm a al asks, snd (own_both wasm a al asks) = own_reach wasm a al asks.
Proof. reflexivity. Qed.

Lemma own_both_given_kinds : forall wasm five parts al asks,
  fst (own_both_given wasm five parts al asks) = own_kinds_given wasm five parts al asks.
Proof. reflexivity. Qed.

Lemma own_both_given_reach : forall wasm five parts al asks,
  snd (own_both_given wasm five parts al asks) = own_reach_given wasm five parts al asks.
Proof. reflexivity. Qed.

(* `own_args_with` of a module, the two ways; and THE THREE COLUMNS, the
   module's trees and their kinds read once (`own_trio`: what a statement asks
   when the module's statement of the fifth rule gives the loop bound). Its
   parts are the three columns (`own_trio_kinds`, `own_trio_reach`,
   `own_trio_args`). *)
Definition own_args_given (wasm : list Z) (parts : list Z) (al : Z) (K : nat) (Sm : list entry) (asks : list ask)
  : list nat :=
  let MT := module_trees wasm in
  own_args_with MT (shapes MT) parts (match exported_fns wasm with Some l => l | None => [] end) al K Sm asks.

Definition own_args (wasm : list Z) (a : answers) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) : list nat :=
  own_args_given wasm (parts_of a) al K Sm asks.

Definition own_trio_given (wasm : list Z) (five parts : list Z) (al : Z) (K : nat) (Sm : list entry)
  (asks : list ask) : list nat * list nat * list nat :=
  let MT := module_trees wasm in
  let sh := shapes MT in
  let ex := match exported_fns wasm with Some l => l | None => [] end in
  (own_kinds_with MT sh five parts ex al asks, own_reach_with MT sh five parts ex al asks,
   own_args_with MT sh parts ex al K Sm asks).

Definition own_trio (wasm : list Z) (a : answers) (al : Z) (K : nat) (Sm : list entry) (asks : list ask)
  : list nat * list nat * list nat :=
  own_trio_given wasm (fives_of a) (parts_of a) al K Sm asks.

Lemma own_trio_kinds : forall wasm a al K Sm asks,
  fst (fst (own_trio wasm a al K Sm asks)) = own_kinds wasm a al asks.
Proof. reflexivity. Qed.

Lemma own_trio_reach : forall wasm a al K Sm asks,
  snd (fst (own_trio wasm a al K Sm asks)) = own_reach wasm a al asks.
Proof. reflexivity. Qed.

Lemma own_trio_args : forall wasm a al K Sm asks,
  snd (own_trio wasm a al K Sm asks) = own_args wasm a al K Sm asks.
Proof. reflexivity. Qed.

Lemma own_trio_given_kinds : forall wasm five parts al K Sm asks,
  fst (fst (own_trio_given wasm five parts al K Sm asks)) = own_kinds_given wasm five parts al asks.
Proof. reflexivity. Qed.

Lemma own_trio_given_reach : forall wasm five parts al K Sm asks,
  snd (fst (own_trio_given wasm five parts al K Sm asks)) = own_reach_given wasm five parts al asks.
Proof. reflexivity. Qed.

Lemma own_trio_given_args : forall wasm five parts al K Sm asks,
  snd (own_trio_given wasm five parts al K Sm asks) = own_args_given wasm parts al K Sm asks.
Proof. reflexivity. Qed.

(* THE SAME COLUMNS WITHOUT A STATEMENT OF THE ROUTINES. The five routines
   and their parts are those of the five heap lists; a statement of the
   routines has the kernel compute those lists among twenty-one (`all_of`).
   Here the five are computed alone, of the candidates handed in for each
   (the module's trees read once for the lists and the columns), and
   `own_trio_heap_all`: with the candidates a statement of the routines asks,
   the columns are those asked of that statement's answers. A run that
   writes no statement of the routines asks this. *)
Definition own_trio_heap (wasm : list Z) (mc : list mcand) (pc : list pcand8) (rc : list rcand) (nc : list ncand)
  (cc : list (Z * Z)) (al : Z) (K : nat) (Sm : list entry) (asks : list ask) : list nat * list nat * list nat :=
  let MT := module_trees wasm in
  let hm := msets_heap_mt MT mc in
  let hp := push8s_heap_mt MT pc in
  let hr := resvs_heap_mt MT rc in
  let hn := mnews_heap_mt MT nc in
  let hc := concats_heap_mt MT cc in
  let five := trues_m hm ++ trues_p hp ++ trues_r hr ++ trues_n hn ++ trues_c hc in
  let parts := parts_m hm ++ parts_p hp ++ parts_r hr ++ parts_n hn ++ parts_c hc in
  let sh := shapes MT in
  let ex := match exported_fns wasm with Some l => l | None => [] end in
  (own_kinds_with MT sh five parts ex al asks, own_reach_with MT sh five parts ex al asks,
   own_args_with MT sh parts ex al K Sm asks).

Definition own_both_heap (wasm : list Z) (mc : list mcand) (pc : list pcand8) (rc : list rcand) (nc : list ncand)
  (cc : list (Z * Z)) (al : Z) (asks : list ask) : list nat * list nat :=
  let MT := module_trees wasm in
  let hm := msets_heap_mt MT mc in
  let hp := push8s_heap_mt MT pc in
  let hr := resvs_heap_mt MT rc in
  let hn := mnews_heap_mt MT nc in
  let hc := concats_heap_mt MT cc in
  let five := trues_m hm ++ trues_p hp ++ trues_r hr ++ trues_n hn ++ trues_c hc in
  let parts := parts_m hm ++ parts_p hp ++ parts_r hr ++ parts_n hn ++ parts_c hc in
  let sh := shapes MT in
  let ex := match exported_fns wasm with Some l => l | None => [] end in
  (own_kinds_with MT sh five parts ex al asks, own_reach_with MT sh five parts ex al asks).

Lemma own_trio_heap_all : forall wasm q al K Sm asks,
  own_trio_heap wasm (q_mset q) (q_push8 q) (q_resv q) (q_mnew q) (q_concat q) al K Sm asks
  = own_trio wasm (all_of wasm q) al K Sm asks.
Proof. reflexivity. Qed.

Lemma own_both_heap_all : forall wasm q al asks,
  own_both_heap wasm (q_mset q) (q_push8 q) (q_resv q) (q_mnew q) (q_concat q) al asks
  = own_both wasm (all_of wasm q) al asks.
Proof. reflexivity. Qed.

(* `own_reach2_with` of a module, the three ways the other columns are asked. *)
Definition own_reach2_given (wasm : list Z) (five parts : list Z) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  own_reach2_with MT (shapes MT) five parts (match exported_fns wasm with Some l => l | None => [] end) al asks.

Definition own_reach2 (wasm : list Z) (a : answers) (al : Z) (asks : list ask) : list nat :=
  own_reach2_given wasm (fives_of a) (parts_of a) al asks.

Definition own_reach2_heap (wasm : list Z) (mc : list mcand) (pc : list pcand8) (rc : list rcand) (nc : list ncand)
  (cc : list (Z * Z)) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  let hm := msets_heap_mt MT mc in
  let hp := push8s_heap_mt MT pc in
  let hr := resvs_heap_mt MT rc in
  let hn := mnews_heap_mt MT nc in
  let hc := concats_heap_mt MT cc in
  let five := trues_m hm ++ trues_p hp ++ trues_r hr ++ trues_n hn ++ trues_c hc in
  let parts := parts_m hm ++ parts_p hp ++ parts_r hr ++ parts_n hn ++ parts_c hc in
  own_reach2_with MT (shapes MT) five parts (match exported_fns wasm with Some l => l | None => [] end) al asks.

Lemma own_reach2_heap_all : forall wasm q al asks,
  own_reach2_heap wasm (q_mset q) (q_push8 q) (q_resv q) (q_mnew q) (q_concat q) al asks
  = own_reach2 wasm (all_of wasm q) al asks.
Proof. reflexivity. Qed.

(* The first global the allocator's own list reads, as the counting columns
   read it (GuardPartOwnShape.v's `lone_gget`) and as the function theorems do
   (GuardPartAllocTree.v's `first_gget`): one reading, written twice. *)
Lemma lone_gget_first : forall t, lone_gget t = first_gget t.
Proof.
  induction t as [| n r IH]; [reflexivity |].
  destruct n as [q i | | | | | | | | | |]; cbn; try exact IH.
  destruct i; cbn; try exact IH; reflexivity.
Qed.

(* Each field is the routine file's own list. *)
Theorem all_print : forall wasm q, a_print (all_of wasm q) = prints_all wasm (q_print q).
Proof. reflexivity. Qed.
Theorem all_copy : forall wasm q, a_copy (all_of wasm q) = copies_all wasm (q_copy q).
Proof. reflexivity. Qed.
Theorem all_concat : forall wasm q, a_concat (all_of wasm q) = concats_all wasm (q_concat q).
Proof. reflexivity. Qed.
Theorem all_streq : forall wasm q, a_streq (all_of wasm q) = streqs_all wasm (q_streq q).
Proof. reflexivity. Qed.
Theorem all_itoa : forall wasm q, a_itoa (all_of wasm q) = itoas_all wasm (q_itoa q).
Proof. reflexivity. Qed.
Theorem all_rot : forall wasm q, a_rot (all_of wasm q) = rots_all wasm (q_rot q).
Proof. reflexivity. Qed.
Theorem all_say : forall wasm q, a_say (all_of wasm q) = says_print wasm (q_say q).
Proof. reflexivity. Qed.
Theorem all_bal : forall wasm q, a_bal (all_of wasm q) = bals_all wasm (q_bal q).
Proof. reflexivity. Qed.
Theorem all_ins : forall wasm q, a_ins (all_of wasm q) = inss_whole wasm (q_ins q).
Proof. reflexivity. Qed.
Theorem all_push8 : forall wasm q, a_push8 (all_of wasm q) = push8s_all wasm (q_push8 q).
Proof. reflexivity. Qed.
Theorem all_mset : forall wasm q, a_mset (all_of wasm q) = msets_whole wasm (q_mset q).
Proof. reflexivity. Qed.
Theorem all_resv : forall wasm q, a_resv (all_of wasm q) = resvs_all wasm (q_resv q).
Proof. reflexivity. Qed.
Theorem all_cmp : forall wasm q, a_cmp (all_of wasm q) = cmps_all wasm (q_cmp q).
Proof. reflexivity. Qed.
Theorem all_hput : forall wasm q, a_hput (all_of wasm q) = hputs_all wasm (q_hput q).
Proof. reflexivity. Qed.
Theorem all_hget : forall wasm q, a_hget (all_of wasm q) = hgets_all wasm (q_hget q).
Proof. reflexivity. Qed.
Theorem all_chars : forall wasm q, a_chars (all_of wasm q) = chars_all wasm (q_chars q).
Proof. reflexivity. Qed.
Theorem all_shash : forall wasm q, a_shash (all_of wasm q) = shashes_all wasm (q_shash q).
Proof. reflexivity. Qed.

Theorem all_mnew : forall wasm q, a_mnew (all_of wasm q) = mnews_all wasm (q_mnew q).
Proof. reflexivity. Qed.

Theorem all_insstr : forall wasm q, a_insstr (all_of wasm q) = inss_string wasm (q_ins q).
Proof. reflexivity. Qed.

Theorem all_msetstr : forall wasm q, a_msetstr (all_of wasm q) = msets_string wasm (q_mset q).
Proof. reflexivity. Qed.

Theorem all_msetheap : forall wasm q, a_msetheap (all_of wasm q) = msets_heap wasm (q_mset q).
Proof. reflexivity. Qed.

Theorem all_push8heap : forall wasm q, a_push8heap (all_of wasm q) = push8s_heap wasm (q_push8 q).
Proof. reflexivity. Qed.

Theorem all_resvheap : forall wasm q, a_resvheap (all_of wasm q) = resvs_heap wasm (q_resv q).
Proof. reflexivity. Qed.

Theorem all_mnewheap : forall wasm q, a_mnewheap (all_of wasm q) = mnews_heap wasm (q_mnew q).
Proof. reflexivity. Qed.

Theorem all_concatheap : forall wasm q, a_concatheap (all_of wasm q) = concats_heap wasm (q_concat q).
Proof. reflexivity. Qed.

Theorem all_roomask : forall wasm q, a_roomask (all_of wasm q) = rooms_asked wasm (map fst (q_mnew q)).
Proof. reflexivity. Qed.

Theorem all_roomcount : forall wasm q, a_roomcount (all_of wasm q) = room_counts wasm (map fst (q_mnew q)).
Proof. reflexivity. Qed.

Theorem all_start : forall wasm q, a_start (all_of wasm q) = starts_ok wasm (q_alloc q).
Proof. reflexivity. Qed.

Theorem all_bodies : forall wasm q, a_bodies (all_of wasm q) = (bodies_of wasm, length (module_trees wasm)).
Proof. reflexivity. Qed.

(* Three counts and no list: the trees that only read, the calls of one of
   them, and the calls in all (GuardPartReadOnly.v). *)
Theorem all_reads : forall wasm q, a_reads (all_of wasm q) = call_counts (module_trees wasm).
Proof. reflexivity. Qed.

(* Nine counts and no list: the calls by what is called. *)
Theorem all_calls : forall wasm q,
  a_calls (all_of wasm q)
  = calls_by (module_trees wasm)
      (trues_m (msets_heap wasm (q_mset q)) ++ trues_p (push8s_heap wasm (q_push8 q))
       ++ trues_r (resvs_heap wasm (q_resv q)) ++ trues_n (mnews_heap wasm (q_mnew q))
       ++ trues_c (concats_heap wasm (q_concat q))).
Proof. reflexivity. Qed.

(* Five counts: the code, the closed functions of it, the exports. *)
Theorem all_closed : forall wasm q,
  a_closed (all_of wasm q)
  = closed_by (module_trees wasm) wasm
      (trues_m (msets_heap wasm (q_mset q)) ++ trues_p (push8s_heap wasm (q_push8 q))
       ++ trues_r (resvs_heap wasm (q_resv q)) ++ trues_n (mnews_heap wasm (q_mnew q))
       ++ trues_c (concats_heap wasm (q_concat q)))
      (parts_m (msets_heap wasm (q_mset q)) ++ parts_p (push8s_heap wasm (q_push8 q))
       ++ parts_r (resvs_heap wasm (q_resv q)) ++ parts_n (mnews_heap wasm (q_mnew q))
       ++ parts_c (concats_heap wasm (q_concat q))).
Proof. reflexivity. Qed.

(* Nine counts (GuardPartShareAsk.v's `guards_of`, three for each): of the
   calls, in every tree of the module, of the routines that keep room, of the
   pushes and of the puts -- the functions the heap lists answer `true` for --
   how many there are, how many lie under the question "is this mine alone"
   still standing, and how many of those are handed the local asked about.
   Numbers; nothing is proved of them. *)
Theorem all_guard : forall wasm q,
  a_guard (all_of wasm q)
  = guards_of (module_trees wasm) (trues_r (resvs_heap wasm (q_resv q)))
    ++ guards_of (module_trees wasm) (trues_p (push8s_heap wasm (q_push8 q)))
    ++ guards_of (module_trees wasm) (trues_m (msets_heap wasm (q_mset q))).
Proof. reflexivity. Qed.

(* A function of a round's list: its tree asks no `memory.grow`, writes only
   globals that are no frontier's, calls nothing without a tree and nothing
   through the table, and every other function it calls is of the round
   before. *)
Lemma clo_round_in : forall pre C f,
  In f (clo_round pre C) ->
  exists l, In (f, Some l) pre /\ forall x, In x l -> In x C.
Proof.
  intros pre C f H. unfold clo_round in H. apply in_flat_map in H. destruct H as ([g o] & Hin & H).
  cbn [fst snd] in H. destruct o as [l |]; [| destruct H].
  destruct (forallb (fun x => existsb (Z.eqb x) C) l) eqn:E; [| destruct H].
  destruct H as [<- | []]. exists l. split; [exact Hin |].
  intros x Hx. rewrite forallb_forall in E. specialize (E x Hx). apply existsb_exists in E.
  destruct E as (y & Hy & Ey). apply Z.eqb_eq in Ey. subst y. exact Hy.
Qed.

(* The module `(func) (func call 0) (export "f" (func 1))`: both functions
   are code, both closed (the second at the second round), and the one
   exported is closed. *)
Example ex_closed :
  let m := [0; 97; 115; 109; 1; 0; 0; 0; 1; 4; 1; 96; 0; 0; 3; 3; 2; 0; 0; 7; 5; 1; 1; 102; 0; 1;
            10; 9; 2; 2; 0; 11; 4; 0; 16; 0; 11] in
  closed_by (module_trees m) m [] [] = [2; 2; 1; 1; 1]%nat /\ exported_fns m = Some [1].
Proof. split; vm_compute; reflexivity. Qed.

(* Seventeen counts and no list: the leaves of the code. *)
Theorem all_leaves : forall wasm q,
  a_leaves (all_of wasm q)
  = leaves_by (module_trees wasm)
      (trues_m (msets_heap wasm (q_mset q)) ++ trues_p (push8s_heap wasm (q_push8 q))
       ++ trues_r (resvs_heap wasm (q_resv q)) ++ trues_n (mnews_heap wasm (q_mnew q))
       ++ trues_c (concats_heap wasm (q_concat q)))
      (parts_m (msets_heap wasm (q_mset q)) ++ parts_p (push8s_heap wasm (q_push8 q))
       ++ parts_r (resvs_heap wasm (q_resv q)) ++ parts_n (mnews_heap wasm (q_mnew q))
       ++ parts_c (concats_heap wasm (q_concat q))).
Proof. reflexivity. Qed.

Theorem all_inc : forall wasm q,
  a_inc (all_of wasm q) = map (fun f => (f, inc_shape (module_trees wasm) f)) (q_inc q).
Proof. reflexivity. Qed.

(* A row `true` of the floor list: the function reads a global first, the
   allocator reads one first that starts as a constant, and the kernel's check
   of a fixed floor holds of the first under the second's start. *)
Theorem all_floor : forall wasm q f al,
  In (f, al, true) (a_floor (all_of wasm q)) ->
  exists gd gl H0 ta,
    floor_of wasm f gd /\ tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl
    /\ module_global wasm gl = Some H0 /\ floor_fixed wasm gd H0 = true.
Proof.
  intros wasm q f al H.
  change (In (f, al, true) (floors_of (module_trees wasm) wasm (q_floor q))) in H.
  unfold floors_of in H. cbv zeta in H. apply in_map_iff in H. destruct H as (c & E & _).
  injection E as <- <- E. unfold floor_ok_mt in E.
  apply andb_true_iff in E. destruct E as [_ E]. unfold floor_under_mt in E.
  destruct (tab (module_trees wasm) (fst c)) as [tf |] eqn:Tf; [| discriminate E].
  destruct (tab (module_trees wasm) (snd c)) as [ta |] eqn:Ta; [| discriminate E].
  destruct (first_gget tf) as [gd |] eqn:Gd; [| discriminate E].
  destruct (first_gget ta) as [gl |] eqn:Gl; [| discriminate E].
  apply andb_true_iff in E. destruct E as [Hn E].
  destruct (module_global wasm gd) as [v |] eqn:Ev; [| discriminate E].
  destruct (module_global wasm gl) as [h0 |] eqn:Eh; [| discriminate E].
  exists gd, gl, h0, ta. split; [exists tf; split; [exact Tf | exact Gd] |].
  split; [reflexivity |]. split; [exact Gl |]. split; [exact Eh |].
  unfold floor_fixed. rewrite Hn, Ev. exact E.
Qed.

(* What else a row `true` asked: the named function is the allocator of a
   module whose start is a heap in the invariant, and the kernel read a tree
   of every body the code section holds. *)
Theorem floor_row_start : forall wasm q f al,
  In (f, al, true) (a_floor (all_of wasm q)) ->
  start_ok wasm al = true /\ bodies_of wasm = length (module_trees wasm).
Proof.
  intros wasm q f al H.
  change (In (f, al, true) (floors_of (module_trees wasm) wasm (q_floor q))) in H.
  unfold floors_of in H. cbv zeta in H. apply in_map_iff in H. destruct H as (c & E & _).
  injection E as <- <- E. unfold floor_ok_mt in E.
  apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. destruct E as [Hr Hs].
  split; [exact Hs | apply Nat.eqb_eq; exact Hr].
Qed.

(* So the floor is at or under the base of the heap the module starts with
   (GuardPartHeapStart.v's `module_heap_start` names that base: what the
   allocator's frontier global starts as), and EVERY LIVE BLOCK OF A HEAP IN
   THE INVARIANT ON THAT BASE IS AT OR ABOVE THE FLOOR. *)
Theorem floor_row_live : forall wasm q f al,
  In (f, al, true) (a_floor (all_of wasm q)) ->
  exists gd v gl H0 ta,
    floor_of wasm f gd /\ module_global wasm gd = Some v
    /\ tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ module_global wasm gl = Some H0
    /\ 0 <= v <= H0
    /\ forall L F m p, GuardPartHeap.heap_inv H0 L F m p -> forall b, L b -> v <= fst b.
Proof.
  intros wasm q f al H.
  destruct (all_floor wasm q f al H) as (gd & gl & H0 & ta & Hfl & Ta & Gl & Eh & Hfix).
  destruct (floor_at_start wasm gd H0 Hfix) as (v & Ev & Hv & _ & _).
  exists gd, v, gl, H0, ta.
  split; [exact Hfl |]. split; [exact Ev |]. split; [exact Ta |]. split; [exact Gl |]. split; [exact Eh |].
  split; [exact Hv |].
  intros L F m p (_ & _ & _ & Hin & _) b Hb.
  destruct (Hin b (or_introl Hb)) as (_ & Bb & _). lia.
Qed.

(* What a row `true` is for: in a chain of steps (GuardPartHeapWorld.v's
   `calls_from`) that started with the floor's global as the module starts it,
   the routine that gives a block up, called on an address UNDER THAT CONSTANT,
   is a step -- and so is the routine that takes a reference. The test of the
   address is a comparison of two numbers; nothing is asked of the globals the
   step finds. *)
Theorem floor_row_drop : forall wasm q dc al0,
  In (dc, al0, true) (a_floor (all_of wasm q)) -> dec_shape (module_trees wasm) dc = true ->
  exists gd v, floor_of wasm dc gd /\ module_global wasm gd = Some v /\
  forall uo bo tbl Env Tgt al gl B mem glo os mem1 glo1 os1 path loc ev s',
    glo gd = v ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
    u32 (loc 0) < u32 v ->
    ends uo bo wasm tbl Env Tgt dc loc mem1 glo1 s' path ev ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros wasm q dc al0 H Hd.
  destruct (all_floor wasm q dc al0 H) as (gd & gl0 & H0 & ta & Hfl & _ & _ & _ & Hfix).
  destruct (floor_at_start wasm gd H0 Hfix) as (v & Ev & _ & Hn & Hcmp).
  exists gd, v. split; [exact Hfl |]. split; [exact Ev |].
  intros uo bo tbl Env Tgt al gl B mem glo os mem1 glo1 os1 path loc ev s' Eg Hc Hlt He.
  refine (calls_drop_static uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 dc gd path loc ev s' Hc Hd Hfl Hn
            _ He).
  rewrite (Hcmp glo (loc 0) Eg). apply Z.ltb_lt. exact Hlt.
Qed.

Theorem floor_row_inc : forall wasm q ic al0,
  In (ic, al0, true) (a_floor (all_of wasm q)) -> inc_shape (module_trees wasm) ic = true ->
  exists gi v, floor_of wasm ic gi /\ module_global wasm gi = Some v /\
  forall uo bo tbl Env Tgt al gl B mem glo os mem1 glo1 os1 path loc ev s',
    glo gi = v ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
    u32 (loc 0) < u32 v ->
    ends uo bo wasm tbl Env Tgt ic loc mem1 glo1 s' path ev ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros wasm q ic al0 H Hi.
  destruct (all_floor wasm q ic al0 H) as (gi & gl0 & H0 & ta & Hfl & _ & _ & _ & Hfix).
  destruct (floor_at_start wasm gi H0 Hfix) as (v & Ev & _ & Hn & Hcmp).
  exists gi, v. split; [exact Hfl |]. split; [exact Ev |].
  intros uo bo tbl Env Tgt al gl B mem glo os mem1 glo1 os1 path loc ev s' Eg Hc Hlt He.
  refine (calls_inc_static uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ic gi path loc ev s' Hc Hi Hfl Hn
            _ He).
  rewrite (Hcmp glo (loc 0) Eg). apply Z.ltb_lt. exact Hlt.
Qed.

(* A module of three functions and three globals: function 0 reads global 0
   first, function 1 global 1, function 2 global 2; each then sets global 2,
   and no body sets another. Global 0 starts as 5, global 1 as 9, global 2
   as 0. The floor function 0 tests is fixed under function 1's start; the
   other way about it is not (9 is above 5); and the global function 2 tests
   is set by a body. (The module has no allocator and no memory: the example
   is of `floor_under_mt`, the part of a row that reads the floor.) *)
Definition ex_floor_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 4; 1; 96; 0; 0;
    3; 4; 3; 0; 0; 0;
    6; 16; 3; 127; 0; 65; 5; 11; 127; 0; 65; 9; 11; 127; 1; 65; 0; 11;
    10; 22; 3; 6; 0; 35; 0; 36; 2; 11; 6; 0; 35; 1; 36; 2; 11; 6; 0; 35; 2; 36; 2; 11 ].

Example ex_floor_rows :
  map (fun c => floor_under_mt (module_trees ex_floor_mod) ex_floor_mod (fst c) (snd c)) [(0, 1); (1, 0); (2, 1)]
  = [true; false; false]
  /\ floors_of (module_trees ex_floor_mod) ex_floor_mod [(0, 1); (1, 0); (2, 1)]
     = [(0, 1, false); (1, 0, false); (2, 1, false)].
Proof. split; vm_compute; reflexivity. Qed.

(* ══ EVERY BODY READ ═══════════════════════════════════════════════════ *)

Lemma somes_map_len : forall (A B : Type) (g : A -> option B) (l : list A),
  (length (somes (map g l)) <= length l)%nat.
Proof.
  intros A B g l. induction l as [|x r IH]; [apply Nat.le_refl |].
  cbn [map somes length]. destruct (g x); cbn [length]; lia.
Qed.

Lemma somes_all : forall (A B : Type) (g : A -> option B) (l : list A),
  length (somes (map g l)) = length l ->
  forall a, In a l -> exists b, g a = Some b /\ In b (somes (map g l)).
Proof.
  intros A B g l. induction l as [|x r IH]; intros Hlen a Ha; [destruct Ha |].
  cbn [map somes length] in Hlen |- *. destruct (g x) as [b|] eqn:Ex.
  - cbn [length] in Hlen. destruct Ha as [-> | Ha].
    + exists b. split; [exact Ex | left; reflexivity].
    + destruct (IH ltac:(lia) a Ha) as (b' & Eb & Hb). exists b'. split; [exact Eb | right; exact Hb].
  - pose proof (somes_map_len A B g r) as Hle. lia.
Qed.

Lemma comb_len : forall (A : Type) (l : list A) (b : nat), length (combine (seq b (length l)) l) = length l.
Proof.
  intros A l. induction l as [|x r IH]; intros b; [reflexivity |].
  cbn [length seq combine]. rewrite IH. reflexivity.
Qed.

Lemma combine_seq_in : forall (A : Type) (l : list A) (b k : nat),
  (k < length l)%nat -> exists e, In ((b + k)%nat, e) (combine (seq b (length l)) l).
Proof.
  intros A l. induction l as [|x r IH]; intros b k Hk; [cbn [length] in Hk; lia |].
  cbn [length seq combine]. destruct k as [|k].
  - exists x. left. rewrite Nat.add_0_r. reflexivity.
  - destruct (IH (S b) k ltac:(cbn [length] in Hk; lia)) as (e & He). exists e. right.
    replace (b + S k)%nat with (S b + k)%nat by lia. exact He.
Qed.

Lemma tab_first : forall (T : list (Z * list node)) x t, In (x, t) T -> exists t', tab T x = Some t'.
Proof.
  induction T as [|[y t0] r IH]; intros x t H; [destruct H |].
  cbn [tab fst snd]. destruct (y =? x) eqn:E; [exists t0; reflexivity |].
  destruct H as [H | H]; [injection H as -> ->; rewrite Z.eqb_refl in E; discriminate E | exact (IH x t H)].
Qed.

(* As many trees as bodies: every body has a tree, at the index the imports'
   count and its place in the code section give. *)
Theorem bodies_read : forall wasm ss nimp es,
  module_sections wasm = Some ss -> code_of ss = Some (nimp, es) ->
  length (module_trees wasm) = length es ->
  forall k, (k < length es)%nat -> exists t, tab (module_trees wasm) (Z.of_nat nimp + Z.of_nat k) = Some t.
Proof.
  intros wasm ss nimp es Es Ec Hlen k Hk.
  unfold module_trees in Hlen |- *. rewrite Es in Hlen |- *. cbv beta iota zeta in Hlen |- *.
  rewrite Ec in Hlen |- *.
  set (g := tree_entry (section_of 1 ss) (section_of 2 ss) (section_of 3 ss) nimp) in *.
  set (C := combine (seq 0 (length es)) es) in *.
  assert (Hlen' : length (somes (map g C)) = length C) by (rewrite Hlen; symmetry; apply comb_len).
  destruct (combine_seq_in _ es 0%nat k Hk) as (e & He).
  destruct (somes_all _ _ g C Hlen' _ He) as ([key tree] & Eg & Hin).
  assert (Ek : key = Z.of_nat nimp + Z.of_nat k).
  { unfold g, tree_entry in Eg. cbn [fst snd] in Eg. destruct (entry_body e); [| discriminate Eg].
    destruct (tree_of _ _ _ _); [| discriminate Eg]. destruct (incb _); [| discriminate Eg].
    injection Eg as <- _. reflexivity. }
  subst key. exact (tab_first _ _ tree Hin).
Qed.

(* The kernel's row of the two counts, equal: every function the module
   defines has a tree. *)
Theorem all_bodies_read : forall wasm q n ss nimp es,
  a_bodies (all_of wasm q) = (n, n) ->
  module_sections wasm = Some ss -> code_of ss = Some (nimp, es) ->
  forall k, (k < length es)%nat -> exists t, tab (module_trees wasm) (Z.of_nat nimp + Z.of_nat k) = Some t.
Proof.
  intros wasm q n ss nimp es Hrow Es Ec.
  rewrite all_bodies in Hrow. injection Hrow as Hb Ht.
  apply (bodies_read wasm ss nimp es Es Ec). rewrite Ht, <- Hb. unfold bodies_of. rewrite Es, Ec. reflexivity.
Qed.

(* So, of a module whose two counts are equal, what GuardPartRoomAsk.v's
   list says of "every function with a tree" it says of EVERY function the
   module defines: each has a tree, and every run of it comes to the routine
   that makes an empty table with a room of sixteen or more, or of half the
   mask word and one. *)
Theorem rooms_asked_all : forall wasm fs f q0 n ss nimp es,
  In (f, true) (rooms_asked wasm fs) ->
  a_bodies (all_of wasm q0) = (n, n) ->
  module_sections wasm = Some ss -> code_of ss = Some (nimp, es) ->
  forall k, (k < length es)%nat ->
  exists t, tab (module_trees wasm) (Z.of_nat nimp + Z.of_nat k) = Some t
    /\ forall uo bo O fuel loc mem glo ev tr o,
         run uo bo O fuel t (mkC loc [] mem glo ev) = (tr, o) ->
         forall q np nr y, In (q, f, np, nr) (calls t) -> In (q, y) tr ->
           np = 1%nat /\ nr = 1%nat /\ cmem y = mem /\ cglo y = glo /\ cev y = ev
           /\ exists v, cstk y = [v] /\ (16 <= u32 v \/ v = room_b loc mem).
Proof.
  intros wasm fs f q0 n ss nimp es H Hrow Es Ec k Hk.
  destruct (all_bodies_read wasm q0 n ss nimp es Hrow Es Ec k Hk) as (t & Ht).
  exists t. split; [exact Ht |].
  exact (rooms_asked_sound wasm fs f H _ t Ht).
Qed.

Print Assumptions all_print.
Print Assumptions all_bal.
Print Assumptions all_ins.
Print Assumptions all_shash.
Print Assumptions all_mnew.
Print Assumptions all_insstr.
Print Assumptions all_roomask.
Print Assumptions all_start.
Print Assumptions all_inc.
Print Assumptions all_reads.
Print Assumptions all_calls.
Print Assumptions all_leaves.
Print Assumptions all_closed.
Print Assumptions all_guard.
Print Assumptions clo_round_in.
Print Assumptions ex_closed.
Print Assumptions bump_len.
Print Assumptions all_floor.
Print Assumptions floor_row_start.
Print Assumptions floor_row_live.
Print Assumptions floor_row_drop.
Print Assumptions floor_row_inc.
Print Assumptions ex_floor_rows.
Print Assumptions bodies_read.
Print Assumptions all_bodies_read.
Print Assumptions rooms_asked_all.
Print Assumptions ex_own_kinds.
Print Assumptions lone_gget_first.
Print Assumptions ex_own_reach2.
