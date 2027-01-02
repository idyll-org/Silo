//! What a compact region holds, and what is counted as it is read out again.
//!
//! A reference in a region may be a block of the region's, which carries
//! `IN_REGION` and a count of its own, or a word that is no block at all: a
//! small `BigInt` (`n << 2 | 3`) or a constructor of no fields (`tag << 2 |
//! 1`). The second kind has no count, no bit and no region before it, and
//! everything that shares, erases or copies must ask which it has first. A
//! block's count is every reference a program holds to it, so reading a value
//! out of a region and letting it go leaves the count where it was.

use std::process::{Command, Stdio};

/// Run `cut` under the leak check, finding cycles as `cycles` says, and answer
/// what it printed and what it said on the way; panics if it does not end well.
fn run(name: &str, cut: &str, cycles: &str) -> (String, String) {
    let dir = scratch::scratch!("silo-regions-{name}-{cycles}-{}", std::process::id());
    let file = dir.join("Regions.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .env("SILO_LEAKS", "1")
        .env("IDYLL_CYCLES", cycles)
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{name}: {}; {said}", out.status);
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        said,
    )
}

/// Nothing outlived the program, and every block of a region was left with
/// the count it was made with.
fn let_go(name: &str, said: &str) {
    for want in [
        "aot: 0 blocks live at exit",
        "aot: 0 regions live at exit",
        "aot: 0 references to blocks in regions miscounted",
    ] {
        assert!(said.contains(want), "{name}: no `{want}` in: {said}");
    }
}

/// Steps of a program, each opening what the program closes after the last.
struct Steps {
    text: String,
    close: String,
    made: usize,
}

impl Steps {
    fn new() -> Steps {
        Steps {
            text: String::new(),
            close: String::new(),
            made: 0,
        }
    }

    fn step(&mut self, open: String, close: &str) {
        self.text.push_str(&format!("  {open}\n"));
        self.close.insert_str(0, close);
    }

    /// `prim op(args)`, its answer bound to a new name, which this answers.
    fn prim(&mut self, op: &str, args: &str, rep: &str) -> String {
        self.made += 1;
        let x = format!("x{}", self.made);
        self.step(format!("prim {op}({args}; μ̃ {x}: {rep}."), ")");
        x
    }

    /// `value`, bound to a new name.
    fn give(&mut self, value: &str) -> String {
        self.made += 1;
        let x = format!("x{}", self.made);
        self.step(format!("<{value} | μ̃ {x}: ptr."), ">");
        x
    }

    /// The reference `v` shared a thousand times by the runtime, one of the
    /// thousand read back and another written over, and the one read shown.
    fn used(&mut self, v: &str) -> String {
        let all = self.prim("stNewArray", &format!("1000, {v}"), "ptr");
        let one = self.prim("stGetArray", &format!("{all}, 999"), "ptr");
        self.prim("stSetArray", &format!("{all}, 0, {one}"), "unit");
        self.prim("display", &one, "str")
    }

    fn done(self, last: &str) -> String {
        format!("{}  {last}{}\n", self.text, self.close)
    }
}

const HEAD: &str = "cut 0
entry a:M/main
answer str

data a:M/Few { None; Few(ptr, ptr, ptr, ptr) }

data a:M/Maybe { Nothing; Just('a) }

roles {
  none = a:M/Maybe.Nothing
  some = a:M/Maybe.Just
}

";

/// The four references every test puts in a region: a small `BigInt`, one too
/// big to be a word, one small and negative, and a constructor of no fields.
fn four(s: &mut Steps) -> [String; 4] {
    let small = s.prim("toBig", "2305843009213693951", "ptr");
    let most = s.prim("toBig", "9223372036854775807", "ptr");
    let large = s.prim("add", &format!("{most}, 1"), "ptr");
    let less = s.prim("toBig", "-7", "ptr");
    let none = s.give("a:M/Few.None");
    [small, large, less, none]
}

/// The four in one constructor, in no region yet.
fn few(s: &mut Steps) -> String {
    let [a, b, c, d] = four(s);
    s.give(&format!("a:M/Few.Few({a}, {b}, {c}, {d})"))
}

/// What [`few`] is, shown.
fn few_shown() -> String {
    format!("Few({})", FOUR.join(", "))
}

const FOUR: [&str; 4] = ["2305843009213693951", "9223372036854775808", "-7", "None"];

/// A definition `a:M/go` that does `steps`, which use `c` and `y`, `n` times
/// over, and then answers `y`.
fn over(steps: Steps) -> String {
    format!(
        "def a:M/go (n: i64, c: ptr, y: ptr; k: ptr) ! {{}} =
  prim le(n, 0; μ̃ u1: unit.
{}, μ̃ u2: unit.
  <y | k>)

",
        steps.done("prim sub(n, 1; μ̃ m: i64. a:M/go(m, c, y; k))")
    )
}

/// `compactAdd` of a value its region holds already, `n` times over, and the
/// value read at the end, beside blocks made since.
fn added(n: u64) -> String {
    let mut turn = Steps::new();
    let c = turn.prim("compactAdd", "c, y", "ptr");
    turn.prim("compactSize", &c, "i64");
    let mut s = Steps::new();
    let few = few(&mut s);
    let c = s.prim("compact", &few, "ptr");
    let y = s.prim("getCompact", &c, "ptr");
    s.step(format!("a:M/go({n}, {c}, {y}; μ̃ z: ptr."), ")");
    // What would be built in the value's place, had it been freed.
    let since = s.give("a:M/Few.Few(z, z, z, z)");
    let text = s.prim("display", "z", "str");
    s.prim("display", &since, "str");
    format!(
        "{HEAD}{}def a:M/main (; k: ptr) =\n{}",
        over(turn),
        s.done(&format!("<{text} | k>"))
    )
}

/// The compact a region's value is added to again holds a reference to it,
/// which was not counted where it was taken and was where it was given up: one
/// off at every `compactAdd`.
#[test]
fn a_value_added_to_the_region_it_is_in_is_counted() {
    let (out, said) = run("added", &added(100), "tracing");
    assert_eq!(out, few_shown());
    let_go("added", &said);
}

/// `program` of a loop that goes round `n` times with the handle `handle`
/// makes of a constructor of the four, doing `turn` with it as `c`, and then
/// shows the value `read` gets of it.
fn looped(n: u64, handle: (&str, &str), turn: Steps, read: &dyn Fn(&mut Steps, &str)) -> String {
    let mut s = Steps::new();
    let few = few(&mut s);
    let c = s.prim(handle.0, &handle.1.replace("few", &few), "ptr");
    s.step(format!("a:M/go({n}, {c}, {few}; μ̃ z: ptr."), ")");
    read(&mut s, &c);
    let text = s.prim("display", "v", "str");
    format!(
        "{HEAD}{}def a:M/main (; k: ptr) =\n{}",
        over(turn),
        s.done(&format!("<{text} | k>"))
    )
}

/// What the `TVar` `c` holds, bound to `v`, read in a transaction of its own.
fn read_var(s: &mut Steps, c: &str) {
    s.prim("stmBegin", "unit", "unit");
    s.step(
        format!("prim stmRead({c}; case {{ a:M/Maybe.Nothing => error \"none\"; a:M/Maybe.Just(v: ptr) =>"),
        "})",
    );
    s.prim("stmCommit", "unit", "bool");
}

/// The same of a value read from a `TVar`, which is in a region every thread
/// reads in place: one off at every read.
#[test]
fn a_value_read_from_a_tvar_is_counted() {
    let mut turn = Steps::new();
    read_var(&mut turn, "c");
    let cut = looped(100, ("stmNew", "few"), turn, &read_var);
    let (out, said) = run("tvar", &cut, "tracing");
    assert_eq!(out, few_shown());
    let_go("tvar", &said);
}

/// And of a compact that crosses between threads, which arrives holding a
/// reference into the region it always named.
#[test]
fn a_value_in_a_compact_sent_through_a_channel_is_counted() {
    let mut turn = Steps::new();
    let ch = turn.prim("channelNew", "unit", "ptr");
    turn.prim("channelSend", &format!("{ch}, c"), "unit");
    let d = turn.prim("channelReceive", &ch, "ptr");
    turn.prim("compactSize", &d, "i64");
    let cut = looped(100, ("compact", "few"), turn, &|s, c| {
        s.step(format!("prim getCompact({c}; μ̃ v: ptr."), ")");
    });
    let (out, said) = run("channel", &cut, "tracing");
    assert_eq!(out, few_shown());
    let_go("channel", &said);
}

/// A garbage cycle that holds a value in a region, in a constructor and in a
/// mutable array: whichever way the cycle is found, freeing it lets go of the
/// region too.
#[test]
fn a_garbage_cycle_lets_go_of_the_region_it_points_into() {
    let mut s = Steps::new();
    let [_, _, _, d] = four(&mut s);
    let few = few(&mut s);
    let c = s.prim("compact", &few, "ptr");
    let y = s.prim("getCompact", &c, "ptr");
    let r = s.prim("newRef", &d, "ptr");
    let arr = s.prim("stNewArray", &format!("4, {y}"), "ptr");
    let knot = s.give(&format!("a:M/Few.Few({r}, {y}, {arr}, {d})"));
    s.prim("setRef", &format!("{r}, {knot}"), "unit");
    let text = s.prim("display", &y, "str");
    let cut = format!(
        "{HEAD}def a:M/main (; k: ptr) =\n{}",
        s.done(&format!("<{text} | k>"))
    );
    for cycles in ["tracing", "trial"] {
        let (out, said) = run("knot", &cut, cycles);
        assert_eq!(out, few_shown(), "{cycles}");
        let_go(cycles, &said);
    }
}

/// Each of the four by itself in a region, all of them in a constructor, in
/// an array and in a record there, the record updated once it is read out, and
/// the constructor copied out of its region and into another: every one shared and erased by the runtime and by the emitted helpers,
/// and read back.
#[test]
fn words_and_blocks_in_a_region_are_read_back() {
    let mut s = Steps::new();
    let [a, b, c, d] = four(&mut s);
    let mut out = Vec::new();
    for v in [&a, &b, &c, &d] {
        let k = s.prim("compact", v, "ptr");
        let x = s.prim("getCompact", &k, "ptr");
        out.push(s.used(&x));
        out.push(s.used(&x));
    }
    // An array, and a record with one of its fields replaced by another.
    let arr = s.give(&format!("[{a}, {b}, {c}]"));
    let k = s.prim("compact", &arr, "ptr");
    let xs = s.prim("getCompact", &k, "ptr");
    let more = s.prim("arrayPush", &format!("{xs}, {b}"), "ptr");
    for i in [0, 1, 2, 3] {
        let x = s.prim("arrayGet", &format!("{more}, {i}"), "ptr");
        out.push(s.used(&x));
    }
    let r = s.give(&format!("record {{ d = {d}, l = {b}, s = {a} }}"));
    let k = s.prim("compact", &r, "ptr");
    let r = s.prim("getCompact", &k, "ptr");
    let r2 = s.prim("extend", &format!("{r}, \"s\", {c}"), "ptr");
    for (r, label) in [(&r, "s"), (&r, "l"), (&r, "d"), (&r2, "s"), (&r2, "l")] {
        let x = s.prim("select", &format!("{r}, \"{label}\""), "ptr");
        out.push(s.used(&x));
    }
    // A constructor, added to a region that holds its large number already,
    // and taken apart while another reference to it is live.
    let k = s.prim("compact", &b, "ptr");
    let big = s.prim("getCompact", &k, "ptr");
    let few = s.give(&format!("a:M/Few.Few({a}, {big}, {c}, {d})"));
    let k2 = s.prim("compactAdd", &format!("{k}, {few}"), "ptr");
    let y = s.prim("getCompact", &k2, "ptr");
    s.step(
        format!("<{y} | case {{ a:M/Few.None => <\"none\" | k>; a:M/Few.Few(f1: ptr, f2: ptr, f3: ptr, f4: ptr) =>"),
        "}>",
    );
    for f in ["f1", "f2", "f3", "f4"] {
        out.push(s.used(f));
    }
    out.push(s.prim("display", &y, "str"));
    // Copied out of the region by a channel, and into another region: in
    // either, blocks of their own, with nothing of the region's about them.
    let ch = s.prim("channelNew", "unit", "ptr");
    s.prim("channelSend", &format!("{ch}, {y}"), "unit");
    let sent = s.prim("channelReceive", &ch, "ptr");
    out.push(s.used(&sent));
    let k = s.prim("compact", &sent, "ptr");
    let k = s.prim("getCompact", &k, "ptr");
    let k = s.prim("compact", &k, "ptr");
    let again = s.prim("getCompact", &k, "ptr");
    out.push(s.used(&again));
    let body = s.done(&format!(
        "prim concatStrings([{}]; k)",
        out.join(", \" \", ")
    ));
    let cut = format!("{HEAD}def a:M/main (; k: ptr) =\n{body}");

    let [a, b, c, d] = FOUR;
    let want = [
        a, a, b, b, c, c, d, d, // alone
        a, b, c, b, // the array
        a, b, d, c, b, // the record
        a, b, c, d, // the constructor
    ]
    .join(" ");
    let want = format!("{want} {0} {0} {0}", few_shown());
    for cycles in ["tracing", "trial"] {
        let (out, said) = run("read-back", &cut, cycles);
        assert_eq!(out, want, "{cycles}");
        let_go(cycles, &said);
    }
}

/// The four shared past `REGION_FLOOR` (2^29) by one array: in no region,
/// where the large one's count alone once said it was in one; and in a region,
/// where the two that are words have no count to read and the large one tells
/// its region every time.
///
/// About 4.3 GB at a time: run it with `cargo test -p silo-cli --test regions
/// -- --ignored`.
#[test]
#[ignore = "holds 2^29 references: about 4.3 GB"]
fn words_and_blocks_shared_past_the_region_floor() {
    let copies = (1u64 << 29) + 4;
    for (i, want) in FOUR.iter().enumerate() {
        for inside in [false, true] {
            let mut s = Steps::new();
            let k = four(&mut s)[i].clone();
            let k = s.prim("compact", &k, "ptr");
            let v = if inside {
                s.prim("getCompact", &k, "ptr")
            } else {
                four(&mut s)[i].clone()
            };
            let all = s.prim("stNewArray", &format!("{copies}, {v}"), "ptr");
            let one = s.prim("stGetArray", &format!("{all}, 7"), "ptr");
            let text = s.prim("display", &one, "str");
            let cut = format!(
                "{HEAD}def a:M/main (; k: ptr) =\n{}",
                s.done(&format!("<{text} | k>"))
            );
            let name = format!("past-floor-{i}-{inside}");
            let (out, said) = run(&name, &cut, "tracing");
            assert_eq!(out, *want, "{name}");
            let_go(&name, &said);
        }
    }
}
