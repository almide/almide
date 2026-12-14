use wasmparser::{Parser, Payload};

static COLLECTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn rc_frames(source: &str) -> String {
    let ir = almide_spine::s5::lower_to_ir("witness_arm_anchors.almd", source).expect("the program lowers");
    let _held = COLLECTING.lock().unwrap_or_else(|e| e.into_inner());
    almide_wasm::witness::start_collecting();
    let wasm = almide_wasm::emit_program(&ir).expect("the program emits");
    let bodies = Parser::new(0).parse_all(&wasm).filter(|p| matches!(p, Ok(Payload::CodeSectionEntry(_)))).count();
    let same: Vec<Option<u32>> = (0..bodies as u32).map(Some).collect();
    let (_, anchors, _) = almide_wasm::witness::bundle::records_with_anchors(&wasm, &wasm, None, &same).expect("the anchors are written");
    anchors.lines().find_map(|l| l.strip_prefix("rc ")).expect("an rc line").to_string()
}

fn arms_without_an_anchor(frames: &str) -> Vec<String> {
    frames
        .split(';')
        .flat_map(|frame| {
            let events: Vec<&str> = frame.split_once('|').map_or("", |(_, e)| e).split_whitespace().collect();
            events
                .windows(2)
                .filter(|w| (w[0].starts_with('(') || w[0].starts_with('|')) && !w[1].starts_with('^'))
                .map(|w| w.join(" "))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn both_arms_of_an_if_name_the_instruction_that_opens_them() {
    let frames = rc_frames(
        "fn width(c: Bool, x: Int) -> Int = {\n\
         \x20 var n = 0\n\
         \x20 if c then { n = string.len(int.to_string(x) + \"a\") } else { n = string.len(int.to_string(x) + \"bb\") }\n\
         \x20 n\n\
         }\n\
         effect fn main() -> Unit = println(\"${width(true, 12)} ${width(false, 345)}\")\n",
    );
    assert!(frames.contains('('), "the program has no branch that releases anything: {frames}");
    assert_eq!(arms_without_an_anchor(&frames), Vec::<String>::new(), "an arm with no anchor is not held to the shipped `if`: {frames}");
}

#[test]
fn both_arms_keep_their_anchors_in_a_function_rewritten_to_a_loop() {
    let frames = rc_frames(
        "fn count(n: Int, acc: Int) -> Int = {\n\
         \x20 var m = acc\n\
         \x20 if n % 2 == 0 then { m = m + string.len(int.to_string(n) + \"a\") } else { m = m + string.len(int.to_string(n) + \"bb\") }\n\
         \x20 if n == 0 then m else count(n - 1, m)\n\
         }\n\
         effect fn main() -> Unit = println(\"${count(9, 0)}\")\n",
    );
    assert!(frames.contains('('), "the program has no branch that releases anything: {frames}");
    assert_eq!(arms_without_an_anchor(&frames), Vec::<String>::new(), "an arm with no anchor is not held to the shipped `if`: {frames}");
}
