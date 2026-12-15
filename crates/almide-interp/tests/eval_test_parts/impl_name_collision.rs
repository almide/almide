const IMPL_NAME_COLLISION_SRC: &str = r#"fn list_len(xs: List[String], i: Int) -> Int = list.len(xs) + i
fn map_len(m: Map[String, Int], i: Int) -> Int = map.len(m) * 100 + i
fn string_len(s: String) -> Int = string.len(s) + 1000
fn int_to_string(n: Int) -> String = "user:" + int.to_string(n)
fn list_map(xs: List[Int], k: Int) -> List[Int] = list.map(xs, (x) => x * k)
fn process_stdin_lines() -> String = "user stdin"

fn main() -> Unit = {
  println(int.to_string(list_len(["a", "b"], 10)))
  println(int.to_string(map_len(["a": 1, "b": 2], 7)))
  println(int.to_string(string_len("abc")))
  println(int_to_string(5))
  println("${list_map([1, 2], 3)}")
  println(process_stdin_lines())
  println(int.to_string(list.len([1, 2, 3])))
  println(int.to_string(string.len("hello")))
  println(int.to_string(map.len(["x": 1])))
  println("${list.map([1, 2], (x) => x + 1)}")
}
"#;

const IMPL_NAME_COLLISION_OUT: &str =
    "12\n207\n1003\nuser:5\n[3, 6]\nuser stdin\n3\n5\n1\n[2, 3]\n";

#[test]
fn a_user_fn_spelled_like_a_stdlib_impl_runs_the_users_body() {
    expect_out(IMPL_NAME_COLLISION_SRC, IMPL_NAME_COLLISION_OUT);
}

#[test]
fn a_self_hosted_body_calls_its_own_sibling_not_the_users_namesake() {
    expect_out(
        r#"import zlib

fn zlib_deflate(n: Int) -> Int = n + 1

effect fn main() -> Unit = {
  let packed = zlib.deflate_level(bytes.from_list([1, 2, 3]), 6)!
  let back = zlib.inflate(packed)!
  println("${bytes.to_list(back)}")
  println(int.to_string(zlib_deflate(1)))
}
"#,
        "[1, 2, 3]\n2\n",
    );
}
