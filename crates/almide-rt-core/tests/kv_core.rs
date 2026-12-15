use almide_rt_core::kv_core::{
    almide_kv_operand, AlmideKvLimits, AlmideKvOp, AlmideKvTables, ALMIDE_KV_ERR_BYTES, ALMIDE_KV_ERR_HOLD, ALMIDE_KV_ERR_KEY,
    ALMIDE_KV_ERR_KEYS, ALMIDE_KV_ERR_OPERAND, ALMIDE_KV_ERR_VALUE,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

const DEFAULT: &str = "65536,1024,1048576,67108864,0,30000";

fn limits(spec: &str) -> AlmideKvLimits {
    AlmideKvLimits::parse(spec).expect("well-formed limits")
}

fn put(t: &AlmideKvTables, store: &str, key: &str, value: &str) {
    t.put(store, key, value, &limits(DEFAULT)).expect("the default limits admit it");
}

fn update(t: &AlmideKvTables, store: &str, key: &str, f: impl FnOnce(Option<String>) -> Option<String>) -> Option<String> {
    let l = limits(DEFAULT);
    let next = f(t.begin(store, key, &l).expect("the key fits"));
    t.commit(store, key, next.as_deref(), &l).expect("the update kept its key");
    next
}

fn add_one(cur: Option<String>) -> Option<String> {
    Some((cur.map_or(0, |t| t.parse::<i64>().expect("the counter holds an Int")) + 1).to_string())
}

#[test]
fn sixty_four_writers_adding_one_leave_sixty_four() {
    let table = Arc::new(AlmideKvTables::new());
    let start = Arc::new(Barrier::new(64));
    let calls = Arc::new(AtomicUsize::new(0));
    let writers: Vec<_> = (0..64)
        .map(|_| {
            let (table, start, calls) = (Arc::clone(&table), Arc::clone(&start), Arc::clone(&calls));
            std::thread::spawn(move || {
                start.wait();
                for _ in 0..100 {
                    update(&table, "counts", "hits", |cur| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        add_one(cur)
                    });
                }
            })
        })
        .collect();
    for w in writers {
        w.join().expect("a writer finished");
    }
    assert_eq!(table.get("counts", "hits").as_deref(), Some("6400"));
    assert_eq!(calls.load(Ordering::SeqCst), 6400, "the update's function ran once per update");
}

#[test]
fn the_same_writers_without_taking_the_key_lose_updates() {
    let table = Arc::new(AlmideKvTables::new());
    let start = Arc::new(Barrier::new(64));
    let writers: Vec<_> = (0..64)
        .map(|_| {
            let (table, start) = (Arc::clone(&table), Arc::clone(&start));
            std::thread::spawn(move || {
                start.wait();
                for _ in 0..100 {
                    let cur = table.get("counts", "hits");
                    std::thread::yield_now();
                    put(&table, "counts", "hits", &add_one(cur).expect("a sum"));
                }
            })
        })
        .collect();
    for w in writers {
        w.join().expect("a writer finished");
    }
    let n: i64 = table.get("counts", "hits").expect("written").parse().expect("an Int");
    assert!(n < 6400, "read-then-write lost no update in 6400 tries: the control measures nothing");
}

#[test]
fn a_read_during_an_update_answers_the_stored_value_and_a_write_waits_for_it() {
    let table = Arc::new(AlmideKvTables::new());
    let l = limits(DEFAULT);
    put(&table, "s", "k", "old");
    assert_eq!(table.begin("s", "k", &l).expect("taken").as_deref(), Some("old"));
    let other = {
        let table = Arc::clone(&table);
        std::thread::spawn(move || {
            assert_eq!(table.get("s", "k").as_deref(), Some("old"), "the update is not visible before its write");
            put(&table, "s", "k", "theirs");
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(table.get("s", "k").as_deref(), Some("old"), "the other write is still waiting");
    table.commit("s", "k", Some("ours"), &l).expect("the update kept its key");
    other.join().expect("the waiting writer finished");
    assert_eq!(table.get("s", "k").as_deref(), Some("theirs"));
}

#[test]
fn keys_and_stores_are_independent_and_delete_removes() {
    let t = AlmideKvTables::new();
    assert_eq!(t.get("a", "k"), None);
    put(&t, "a", "k", "1");
    put(&t, "b", "k", "2");
    put(&t, "a", "", "empty key");
    put(&t, "", "k", "empty store");
    assert_eq!(t.get("a", "k").as_deref(), Some("1"));
    assert_eq!(t.get("b", "k").as_deref(), Some("2"));
    assert_eq!(t.get("a", "").as_deref(), Some("empty key"));
    assert_eq!(t.get("", "k").as_deref(), Some("empty store"));
    put(&t, "ab", "c", "x");
    assert_eq!(t.get("a", "bc"), None);
    t.delete("a", "k");
    assert_eq!(t.get("a", "k"), None);
    t.delete("a", "k");
    t.delete("never written", "k");
    assert_eq!(update(&t, "a", "k", |cur| cur), None, "an update answering none on an absent key leaves it absent");
    assert_eq!(update(&t, "b", "k", |_| None), None);
    assert_eq!(t.get("b", "k"), None);
    put(&t, "a", "e", "");
    assert_eq!(t.get("a", "e").as_deref(), Some(""), "the empty text is a value, not absence");
}

#[test]
fn a_key_given_up_half_way_is_free_for_another_thread() {
    let table = Arc::new(AlmideKvTables::new());
    let l = limits(DEFAULT);
    put(&table, "s", "k", "7");
    assert_eq!(table.begin("s", "k", &l).expect("taken").as_deref(), Some("7"));
    assert_eq!(table.begin("s", "absent", &l).expect("taken"), None);
    table.abandon("s", "k");
    table.abandon("s", "absent");
    table.abandon("s", "never taken");
    let other = {
        let table = Arc::clone(&table);
        std::thread::spawn(move || {
            assert_eq!(update(&table, "s", "k", add_one).as_deref(), Some("8"));
            assert_eq!(update(&table, "s", "absent", add_one).as_deref(), Some("1"));
        })
    };
    other.join().expect("the other thread was not left waiting");
    assert_eq!(table.get("s", "k").as_deref(), Some("8"));
}

#[test]
fn the_thread_holding_a_key_takes_it_again() {
    let t = AlmideKvTables::new();
    let l = limits(DEFAULT);
    put(&t, "s", "k", "1");
    assert_eq!(t.begin("s", "k", &l).expect("taken").as_deref(), Some("1"));
    assert_eq!(update(&t, "s", "k", add_one).as_deref(), Some("2"));
    assert_eq!(t.begin("s", "k", &l).expect("taken").as_deref(), Some("2"));
    t.commit("s", "k", None, &l).expect("the update kept its key");
    assert_eq!(t.get("s", "k"), None);
    assert_eq!(t.size("s"), (0, 0), "nothing is left counted");
}

#[test]
fn updates_of_absent_keys_that_never_come_back_are_bounded_by_max_keys() {
    let t = AlmideKvTables::new();
    let l = limits("4,16,16,1024,0,80");
    for key in ["a", "b", "c", "d"] {
        assert_eq!(t.begin("s", key, &l).expect("taken"), None);
    }
    assert_eq!((t.held("s"), t.size("s")), (4, (0, 0)), "four cells, none of them a stored key");
    assert_eq!(t.begin("s", "e", &l), Err(ALMIDE_KV_ERR_KEYS.to_string()));
    assert_eq!(t.held("s"), 4);
    assert_eq!(t.begin("s", "a", &l).expect("taken again"), None);
    t.put("s", "z", "1", &l).expect("a stored key within max_keys");
    assert_eq!((t.held("s"), t.size("s")), (4, (1, 2)));
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(t.begin("s", "e", &l).expect("taken"), None);
    assert_eq!(t.held("s"), 1);
    assert_eq!(t.commit("s", "b", Some("late"), &l), Err(ALMIDE_KV_ERR_HOLD.to_string()));
    assert_eq!(t.get("s", "b"), None);
    t.commit("s", "e", Some("1"), &l).expect("the update kept its key");
    assert_eq!((t.held("s"), t.size("s")), (0, (2, 4)));
}

#[test]
fn a_full_store_still_takes_and_updates_an_absent_key() {
    let t = AlmideKvTables::new();
    let l = limits("2,4,8,64,0,30000");
    t.put("s", "a", "1", &l).expect("the first key");
    t.put("s", "b", "2", &l).expect("the second key");
    assert_eq!(t.begin("s", "c", &l).expect("taken"), None);
    assert_eq!(t.held("s"), 1);
    t.commit("s", "c", None, &l).expect("the update kept its key");
    assert_eq!(t.begin("s", "a", &l).expect("taken").as_deref(), Some("1"));
    assert_eq!(t.held("s"), 0, "a stored key under update is no held cell");
    t.abandon("s", "a");
    assert_eq!((t.held("s"), t.size("s")), (0, (2, 4)));
    let closed = limits("0,4,8,64,0,30000");
    assert_eq!(t.begin("none", "k", &closed), Err(ALMIDE_KV_ERR_KEYS.to_string()));
}

#[test]
fn a_write_past_a_limit_is_refused_and_changes_nothing() {
    let t = AlmideKvTables::new();
    let l = limits("2,4,8,20,0,30000");
    assert_eq!(t.put("s", "12345", "v", &l), Err(ALMIDE_KV_ERR_KEY.to_string()));
    assert_eq!(t.put("s", "k", "123456789", &l), Err(ALMIDE_KV_ERR_VALUE.to_string()));
    assert_eq!(t.size("s"), (0, 0));
    t.put("s", "a", "1", &l).expect("the first key");
    t.put("s", "b", "2", &l).expect("the second key");
    assert_eq!(t.put("s", "c", "3", &l), Err(ALMIDE_KV_ERR_KEYS.to_string()));
    assert_eq!(t.get("s", "c"), None);
    t.put("s", "a", "12345678", &l).expect("a replacement within the bounds");
    t.put("s", "b", "12345678", &l).expect("18 bytes in all");
    assert_eq!(t.size("s"), (2, 18));
    t.delete("s", "b");
    assert_eq!(t.put("s", "long", "12345678", &l), Err(ALMIDE_KV_ERR_BYTES.to_string()));
    t.put("s", "long", "1234567", &l).expect("20 bytes in all");
    assert_eq!(t.size("s"), (2, 20));
    assert_eq!(t.begin("s", "12345", &l), Err(ALMIDE_KV_ERR_KEY.to_string()));
    assert_eq!(t.begin("s", "a", &l).expect("taken").as_deref(), Some("12345678"));
    assert_eq!(t.commit("s", "a", Some("123456789"), &l), Err(ALMIDE_KV_ERR_VALUE.to_string()));
    assert_eq!(t.get("s", "a").as_deref(), Some("12345678"));
    let other = std::thread::scope(|s| s.spawn(|| t.put("s", "a", "x", &l)).join().expect("not left waiting"));
    assert_eq!(other, Ok(()), "the refused update gave its key back");
    t.delete("s", "long");
    assert_eq!(t.begin("s", "new", &l).expect("taken"), None);
    assert_eq!(t.commit("s", "new", Some("123456789"), &l), Err(ALMIDE_KV_ERR_VALUE.to_string()));
    assert_eq!(t.size("s"), (1, 2));
}

#[test]
fn limits_are_those_of_the_handle_a_write_comes_through() {
    let t = AlmideKvTables::new();
    let (small, large) = (limits("1,8,8,64,0,30000"), limits("4,8,8,64,0,30000"));
    t.put("s", "a", "1", &large).expect("first");
    t.put("s", "b", "2", &large).expect("second");
    assert_eq!(t.put("s", "c", "3", &small), Err(ALMIDE_KV_ERR_KEYS.to_string()), "the small handle sees a full store");
    t.put("s", "c", "3", &large).expect("the large handle still has room");
    let none = limits("-1,-1,-1,-1,-1,-1");
    assert_eq!((none.max_keys, none.max_key_bytes, none.max_value_bytes, none.max_bytes, none.ttl), (0, 0, 0, 0, None));
    assert_eq!(none.hold, Duration::from_millis(1));
    assert_eq!(t.put("z", "", "", &none), Err(ALMIDE_KV_ERR_KEYS.to_string()));
}

#[test]
fn an_entry_past_its_time_is_absent_and_gives_its_room_back() {
    let t = AlmideKvTables::new();
    let brief = limits("1,8,8,64,40,30000");
    let kept = limits("1,8,8,64,0,30000");
    t.put("s", "a", "1", &brief).expect("stored");
    assert_eq!(t.get("s", "a").as_deref(), Some("1"));
    assert_eq!(t.put("s", "b", "2", &kept), Err(ALMIDE_KV_ERR_KEYS.to_string()), "the store is full while `a` lives");
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(t.get("s", "a"), None, "past its time");
    t.put("s", "b", "2", &kept).expect("the room of the expired entry");
    assert_eq!(t.size("s"), (1, 2));
    t.put("t", "k", "9", &brief).expect("stored");
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(t.begin("t", "k", &brief).expect("taken"), None);
    t.commit("t", "k", Some("1"), &brief).expect("the update kept its key");
    assert_eq!(t.get("t", "k").as_deref(), Some("1"));
    t.put("t", "k", "2", &kept).expect("stored");
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(t.get("t", "k").as_deref(), Some("2"));
}

#[test]
fn an_update_past_its_hold_loses_the_key_and_its_commit_is_refused() {
    let table = Arc::new(AlmideKvTables::new());
    let l = limits("8,8,8,64,0,60");
    put(&table, "s", "k", "1");
    assert_eq!(table.begin("s", "k", &l).expect("taken").as_deref(), Some("1"));
    let started = std::time::Instant::now();
    let other = {
        let table = Arc::clone(&table);
        std::thread::spawn(move || update(&table, "s", "k", add_one))
    };
    assert_eq!(other.join().expect("the other writer finished").as_deref(), Some("2"));
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(50), "the writer did not wait for the hold: {waited:?}");
    assert!(waited < Duration::from_secs(10), "the writer waited far past the hold: {waited:?}");
    assert_eq!(table.commit("s", "k", Some("late"), &l), Err(ALMIDE_KV_ERR_HOLD.to_string()));
    assert_eq!(table.get("s", "k").as_deref(), Some("2"));
    assert_eq!(table.commit("s", "never", Some("x"), &l), Err(ALMIDE_KV_ERR_HOLD.to_string()));
    assert_eq!(table.get("s", "never"), None);
}

#[test]
fn a_late_commit_that_nobody_overtook_still_lands() {
    let t = AlmideKvTables::new();
    let l = limits("8,8,8,64,0,20");
    assert_eq!(t.begin("s", "k", &l).expect("taken"), None);
    std::thread::sleep(Duration::from_millis(60));
    t.commit("s", "k", Some("1"), &l).expect("nobody took the key over");
    assert_eq!(t.get("s", "k").as_deref(), Some("1"));
}

#[test]
fn the_text_form_carries_limits_id_and_key_in_one_operand() {
    assert_eq!(almide_kv_operand("1,2,3,4,5,6;3\ns/akey"), Some(("1,2,3,4,5,6", "s/a", "key")));
    assert_eq!(almide_kv_operand("x;0\n"), Some(("x", "", "")));
    assert_eq!(almide_kv_operand("x;2\néé\nk"), Some(("x", "éé", "\nk")), "the id's length is in characters");
    assert_eq!(almide_kv_operand("x;3\nab"), None, "an id shorter than its length");
    assert_eq!(almide_kv_operand("no separator"), None);
    assert_eq!(almide_kv_operand("x\nab"), None, "no length");

    let t = AlmideKvTables::new();
    let at = |key: &str| format!("{DEFAULT};8\ns//count{key}");
    assert_eq!(t.call(AlmideKvOp::Get, &at("k"), ""), Ok("0".to_string()));
    assert_eq!(t.call(AlmideKvOp::Put, &at("k"), "v"), Ok(String::new()));
    assert_eq!(t.call(AlmideKvOp::Get, &at("k"), ""), Ok("1v".to_string()));
    assert_eq!(t.get("s//count", "k").as_deref(), Some("v"));
    assert_eq!(t.call(AlmideKvOp::Begin, &at("k"), ""), Ok("1v".to_string()));
    assert_eq!(t.call(AlmideKvOp::Commit, &at("k"), "10"), Ok(String::new()));
    assert_eq!(t.call(AlmideKvOp::Get, &at("k"), ""), Ok("10".to_string()), "the value `0`, not absence");
    assert_eq!(t.call(AlmideKvOp::Begin, &at("k"), ""), Ok("10".to_string()));
    assert_eq!(t.call(AlmideKvOp::Commit, &at("k"), ""), Ok(String::new()), "the empty text gives the key back unchanged");
    assert_eq!(t.call(AlmideKvOp::Get, &at("k"), ""), Ok("10".to_string()));
    assert_eq!(t.call(AlmideKvOp::Begin, &at("k"), ""), Ok("10".to_string()));
    assert_eq!(t.call(AlmideKvOp::Commit, &at("k"), "0"), Ok(String::new()));
    assert_eq!(t.call(AlmideKvOp::Get, &at("k"), ""), Ok("0".to_string()), "`0` removed the key");
    assert_eq!(t.call(AlmideKvOp::Delete, &at("k"), ""), Ok(String::new()));
    for bad in ["", "65536,1024;1\nsk", "a,b,c,d,e,f;1\nsk", &format!("{DEFAULT},7;1\nsk")] {
        assert_eq!(t.call(AlmideKvOp::Put, bad, "v"), Err(ALMIDE_KV_ERR_OPERAND.to_string()), "{bad:?}");
    }
    assert_eq!(t.call(AlmideKvOp::Begin, &at("k"), ""), Ok("0".to_string()));
    assert_eq!(t.call(AlmideKvOp::Commit, &at("k"), "2"), Err(ALMIDE_KV_ERR_OPERAND.to_string()));
}
