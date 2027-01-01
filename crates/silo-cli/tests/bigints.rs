//! `BigInt`s either side of the line between the ones that are a word (`n <<
//! 2 | 3`, for `n` in `-2^61..2^61`) and the ones that are a block: the same
//! answers whichever form a number is in, and whichever form each operand of a
//! primitive is in -- arithmetic that leaves the small form and comes back to
//! it, `toInt` of both, and `show`, `hash` and `==`, which read a word without
//! knowing its type, telling a small number from a constructor.
//!
//! Every answer here is what the runtime gave before small `BigInt`s were
//! words, when every one was a block, and what `num_bigint` says.

use std::process::{Command, Stdio};

/// Run `cut`, and answer its standard output, standard error and whether it
/// ended well.
fn run(name: &str, cut: &str) -> (String, String, bool) {
    let dir = scratch::scratch!("silo-bigints-{name}-{}", std::process::id());
    let file = dir.join("Big.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

/// A check: Cut that binds a `str` called `s`, in steps that each open
/// something the check closes after it, and what `s` should be.
struct Check {
    steps: Vec<(String, &'static str)>,
    want: &'static str,
}

/// `prim op(args; μ̃ name: rep.` -- closed by `)`.
fn p(op: &str, args: &str, name: &str, rep: &str) -> (String, &'static str) {
    (format!("prim {op}({args}; μ̃ {name}: {rep}."), ")")
}

/// `<value | μ̃ name: rep.` -- closed by `>`.
fn give(value: &str, name: &str, rep: &str) -> (String, &'static str) {
    (format!("<{value} | μ̃ {name}: {rep}."), ">")
}

/// A call of a definition of one continuation: closed by `)`.
fn call(f: &str, args: &str, name: &str, rep: &str) -> (String, &'static str) {
    (format!("{f}({args}; μ̃ {name}: {rep}."), ")")
}

fn check(want: &'static str, steps: Vec<(String, &'static str)>) -> Check {
    Check { steps, want }
}

/// `x`, a `BigInt`, shown: the last step of most checks.
fn shown(x: &str) -> (String, &'static str) {
    p("display", x, "s", "str")
}

/// A program that runs every check and prints what each gave, a line each.
fn program(checks: &[Check]) -> String {
    let mut out = String::from(
        "cut 0
entry t:M/main
answer str

data t:M/Box { Empty; Box(ptr) }

def t:M/isZero (a: ptr; k: ptr) ! {} =
  prim eq(a, 0; μ̃ u1: unit. <\"no\" | k>, μ̃ u2: unit. <\"yes\" | k>)

def t:M/less (a: ptr, b: ptr; k: ptr) ! {} =
  prim lt(a, b; μ̃ u1: unit. <\"no\" | k>, μ̃ u2: unit. <\"yes\" | k>)

def t:M/fib (n: i64, a: ptr, b: ptr; k: ptr) ! {} =
  prim eq(n, 0; μ̃ u1: unit.
    prim add(a, b; μ̃ c: ptr.
      prim sub(n, 1; μ̃ m: i64.
        t:M/fib(m, b, c; k))), μ̃ u2: unit.
    <a | k>)

",
    );
    for (i, c) in checks.iter().enumerate() {
        out.push_str(&format!("def t:M/c{i} (; k: ptr) ! {{}} =\n"));
        let mut close = String::new();
        for (open, closer) in &c.steps {
            out.push_str(&format!("  {open}\n"));
            close.insert_str(0, closer);
        }
        out.push_str(&format!("  <s | k>{close}\n\n"));
    }
    out.push_str("def t:M/main (; k: ptr) =\n");
    let mut close = String::new();
    let mut parts = Vec::new();
    for i in 0..checks.len() {
        out.push_str(&format!("  t:M/c{i}(; μ̃ s{i}: str.\n"));
        close.push(')');
        parts.push(format!("s{i}"));
    }
    out.push_str(&format!(
        "  prim concatStrings([{}]; k){close}\n",
        parts.join(", \"\\n\", ")
    ));
    out
}

const A: &str = "2305843009213693951"; // 2^61 - 1, the greatest small one
const B: &str = "2305843009213693952"; // 2^61
const MIN: &str = "-2305843009213693952"; // -2^61, the least small one

fn checks() -> Vec<Check> {
    vec![
        // The greatest and least small ones, and one past each.
        check(A, vec![p("toBig", A, "a", "ptr"), shown("a")]),
        check(
            B,
            vec![
                p("toBig", A, "a", "ptr"),
                p("add", "a, 1", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            "4611686018427387902",
            vec![
                p("toBig", A, "a", "ptr"),
                p("toBig", A, "b", "ptr"),
                p("add", "a, b", "c", "ptr"),
                shown("c"),
            ],
        ),
        check(MIN, vec![p("toBig", MIN, "a", "ptr"), shown("a")]),
        check(
            "-2305843009213693953",
            vec![
                p("toBig", MIN, "a", "ptr"),
                p("sub", "a, 1", "b", "ptr"),
                shown("b"),
            ],
        ),
        // `Int`s too big to be small: 2^62, and the ends of `Int`.
        check(
            "4611686018427387904",
            vec![p("toBig", "4611686018427387904", "a", "ptr"), shown("a")],
        ),
        check(
            "9223372036854775807",
            vec![p("toBig", "9223372036854775807", "a", "ptr"), shown("a")],
        ),
        check(
            "-9223372036854775808",
            vec![p("toBig", "-9223372036854775808", "a", "ptr"), shown("a")],
        ),
        // 2^63 and 2^64.
        check(
            "9223372036854775808",
            vec![
                p("toBig", "9223372036854775807", "a", "ptr"),
                p("add", "a, 1", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            "18446744073709551616",
            vec![
                p("toBig", "9223372036854775807", "a", "ptr"),
                p("add", "a, 1", "b", "ptr"),
                p("mul", "b, 2", "c", "ptr"),
                shown("c"),
            ],
        ),
        // Products: one that leaves the small form, one that just stays in
        // it, one past `Int`, and negative ones either side of the least.
        check(
            "4611686018427387904",
            vec![
                p("toBig", "2147483648", "a", "ptr"),
                p("mul", "a, a", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            "2305843006213062001",
            vec![
                p("toBig", "1518500249", "a", "ptr"),
                p("mul", "a, a", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            "9223372030926249001",
            vec![
                p("toBig", "3037000499", "a", "ptr"),
                p("mul", "a, a", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            MIN,
            vec![
                p("toBig", "-1152921504606846976", "a", "ptr"),
                p("mul", "a, 2", "b", "ptr"),
                shown("b"),
            ],
        ),
        check(
            "-4611686018427387904",
            vec![
                p("toBig", "-1152921504606846976", "a", "ptr"),
                p("mul", "a, 4", "b", "ptr"),
                shown("b"),
            ],
        ),
        // A sum that leaves the small form and a difference that comes back:
        // the same number as the one it started from, by `==` too.
        check(
            "2305843009213693951 True",
            vec![
                p("toBig", A, "a", "ptr"),
                p("add", "a, 10", "b", "ptr"),
                p("sub", "b, 10", "c", "ptr"),
                p("eq", "c, a", "e", "bool"),
                p("display", "c", "x", "str"),
                p("display", "e", "y", "str"),
                p("concatStrings", "[x, \" \", y]", "s", "str"),
            ],
        ),
        check(
            "5",
            vec![
                p("toBig", "4611686018427387904", "a", "ptr"),
                p("toBig", "4611686018427387899", "b", "ptr"),
                p("sub", "a, b", "c", "ptr"),
                shown("c"),
            ],
        ),
        // `toInt` of both forms: the low 64 bits.
        check(
            A,
            vec![
                p("toBig", A, "a", "ptr"),
                p("toInt", "a", "n", "i64"),
                p("display", "n", "s", "str"),
            ],
        ),
        check(
            "9223372036854775807",
            vec![
                p("toBig", "9223372036854775807", "a", "ptr"),
                p("toInt", "a", "n", "i64"),
                p("display", "n", "s", "str"),
            ],
        ),
        check(
            "5 -9223372036854775808",
            vec![
                p("toBig", "9223372036854775807", "a", "ptr"),
                p("add", "a, 1", "b", "ptr"),
                p("toInt", "b", "m", "i64"),
                p("mul", "b, 2", "c", "ptr"),
                p("add", "c, 5", "d", "ptr"),
                p("toInt", "d", "n", "i64"),
                p("display", "n", "x", "str"),
                p("display", "m", "y", "str"),
                p("concatStrings", "[x, \" \", y]", "s", "str"),
            ],
        ),
        // `show` as well as `display`, and negative ones.
        check(
            "42 -7",
            vec![
                p("toBig", "42", "a", "ptr"),
                p("toBig", "-7", "b", "ptr"),
                p("show", "a", "x", "str"),
                p("show", "b", "y", "str"),
                p("concatStrings", "[x, \" \", y]", "s", "str"),
            ],
        ),
        // In data, beside a nullary constructor: a small number is shown as
        // a number, and a constructor as itself.
        check(
            "Box(5) Box(4611686018427387904) Empty Box(Empty)",
            vec![
                p("toBig", "5", "a", "ptr"),
                give("t:M/Box.Box(a)", "b", "ptr"),
                p("toBig", "4611686018427387904", "c", "ptr"),
                give("t:M/Box.Box(c)", "d", "ptr"),
                give("t:M/Box.Empty", "e", "ptr"),
                give("t:M/Box.Box(e)", "f", "ptr"),
                p("show", "b", "w", "str"),
                p("show", "d", "x", "str"),
                p("show", "e", "y", "str"),
                p("show", "f", "z", "str"),
                p(
                    "concatStrings",
                    "[w, \" \", x, \" \", y, \" \", z]",
                    "s",
                    "str",
                ),
            ],
        ),
        // `==` and `hash` of data holding a number made small again by
        // arithmetic, and one made small at once.
        check(
            "True False True",
            vec![
                p("toBig", B, "a", "ptr"),
                p("add", "a, 5", "b", "ptr"),
                p("sub", "b, a", "c", "ptr"),
                p("toBig", "5", "d", "ptr"),
                p("toBig", "6", "e", "ptr"),
                give("t:M/Box.Box(c)", "bc", "ptr"),
                give("t:M/Box.Box(d)", "bd", "ptr"),
                give("t:M/Box.Box(e)", "be", "ptr"),
                p("eq", "bc, bd", "x", "bool"),
                p("eq", "bd, be", "y", "bool"),
                p("hash", "bc", "hc", "i64"),
                p("hash", "bd", "hd", "i64"),
                p("eq", "hc, hd", "z", "bool"),
                p("display", "x", "sx", "str"),
                p("display", "y", "sy", "str"),
                p("display", "z", "sz", "str"),
                p("concatStrings", "[sx, \" \", sy, \" \", sz]", "s", "str"),
            ],
        ),
        // Comparisons across the two forms, and against an `Int`.
        check(
            "True False True True False False True True",
            vec![
                p("toBig", A, "a", "ptr"),
                p("add", "a, 1", "b", "ptr"),
                p("toBig", MIN, "c", "ptr"),
                p("sub", "c, 1", "d", "ptr"),
                p("toBig", "5", "f", "ptr"),
                p("lt", "a, b", "r1", "bool"),
                p("lt", "b, a", "r2", "bool"),
                p("lt", "d, f", "r3", "bool"),
                p("ge", "f, 5", "r4", "bool"),
                p("gt", "f, 6", "r5", "bool"),
                p("ne", "f, 5", "r6", "bool"),
                p("eq", "b, 2305843009213693952", "r7", "bool"),
                p("le", "d, c", "r8", "bool"),
                p("display", "r1", "s1", "str"),
                p("display", "r2", "s2", "str"),
                p("display", "r3", "s3", "str"),
                p("display", "r4", "s4", "str"),
                p("display", "r5", "s5", "str"),
                p("display", "r6", "s6", "str"),
                p("display", "r7", "s7", "str"),
                p("display", "r8", "s8", "str"),
                p(
                    "concatStrings",
                    "[s1, \" \", s2, \" \", s3, \" \", s4, \" \", s5, \" \", s6, \" \", s7, \" \", s8]",
                    "s",
                    "str",
                ),
            ],
        ),
        // A test with two continuations, as a literal pattern is compiled.
        check(
            "yes yes no yes no",
            vec![
                p("toBig", "0", "z", "ptr"),
                p("toBig", "1", "o", "ptr"),
                p("sub", "o, 1", "z2", "ptr"),
                p("toBig", B, "h", "ptr"),
                call("t:M/isZero", "z", "s1", "str"),
                call("t:M/isZero", "z2", "s2", "str"),
                call("t:M/isZero", "h", "s3", "str"),
                call("t:M/less", "o, h", "s4", "str"),
                call("t:M/less", "h, o", "s5", "str"),
                p(
                    "concatStrings",
                    "[s1, \" \", s2, \" \", s3, \" \", s4, \" \", s5]",
                    "s",
                    "str",
                ),
            ],
        ),
        // An `Int` on the left of a `BigInt`.
        check(
            "2305843009213693952 -5",
            vec![
                p("toBig", MIN, "a", "ptr"),
                p("sub", "0, a", "b", "ptr"),
                p("toBig", "5", "c", "ptr"),
                p("sub", "0, c", "d", "ptr"),
                p("display", "b", "x", "str"),
                p("display", "d", "y", "str"),
                p("concatStrings", "[x, \" \", y]", "s", "str"),
            ],
        ),
        // Division and remainder truncate, as `num_bigint`'s do.
        check(
            "2305843009213693952 2305843009213693952 3 -3 -1 1 2305843009213693952",
            vec![
                p("toBig", "4611686018427387904", "a", "ptr"),
                p("div", "a, 2", "r1", "ptr"),
                p("toBig", MIN, "b", "ptr"),
                p("div", "b, -1", "r2", "ptr"),
                p("toBig", "7", "c", "ptr"),
                p("div", "c, 2", "r3", "ptr"),
                p("toBig", "-7", "d", "ptr"),
                p("div", "d, 2", "r4", "ptr"),
                p("mod", "d, 2", "r5", "ptr"),
                p("mod", "c, -2", "r6", "ptr"),
                p("neg", "b", "r7", "ptr"),
                p("display", "r1", "s1", "str"),
                p("display", "r2", "s2", "str"),
                p("display", "r3", "s3", "str"),
                p("display", "r4", "s4", "str"),
                p("display", "r5", "s5", "str"),
                p("display", "r6", "s6", "str"),
                p("display", "r7", "s7", "str"),
                p(
                    "concatStrings",
                    "[s1, \" \", s2, \" \", s3, \" \", s4, \" \", s5, \" \", s6, \" \", s7]",
                    "s",
                    "str",
                ),
            ],
        ),
        // The runtime's own primitives, reading a small one.
        check(
            "8 1180591620717411303424 8 5.0",
            vec![
                p("toBig", "12", "a", "ptr"),
                p("toBig", "10", "b", "ptr"),
                p("bitAnd", "a, b", "c", "ptr"),
                p("toBig", "1", "d", "ptr"),
                p("shl", "d, 70", "e", "ptr"),
                p("toBig", "255", "f", "ptr"),
                p("popCount", "f", "g", "i64"),
                p("toBig", "5", "h", "ptr"),
                p("toFloat", "h", "i", "f64"),
                p("display", "c", "s1", "str"),
                p("display", "e", "s2", "str"),
                p("display", "g", "s3", "str"),
                p("display", "i", "s4", "str"),
                p(
                    "concatStrings",
                    "[s1, \" \", s2, \" \", s3, \" \", s4]",
                    "s",
                    "str",
                ),
            ],
        ),
        // In an array, a compact region and a `Ref`, where they are read by
        // their descriptors: shown, hashed as an array of the `Int`s they
        // equal, and read back to do arithmetic on.
        check(
            "#[5, 4611686018427387904, -3] #[5, 4611686018427387904, -3] True 6 -2",
            vec![
                p("toBig", "5", "a", "ptr"),
                p("toBig", "4611686018427387904", "b", "ptr"),
                p("toBig", "-3", "c", "ptr"),
                give("[a, b, c]", "xs", "ptr"),
                p("compact", "xs", "r", "ptr"),
                p("getCompact", "r", "ys", "ptr"),
                give("[5, 4611686018427387904, -3]", "ns", "ptr"),
                p("hash", "ys", "h1", "i64"),
                p("hash", "ns", "h2", "i64"),
                p("eq", "h1, h2", "e", "bool"),
                p("arrayGet", "ys, 0", "y0", "ptr"),
                p("add", "y0, 1", "z", "ptr"),
                p("newRef", "c", "cell", "ptr"),
                p("getRef", "cell", "g", "ptr"),
                p("add", "g, 1", "w", "ptr"),
                p("show", "xs", "s1", "str"),
                p("show", "ys", "s2", "str"),
                p("display", "e", "s3", "str"),
                p("display", "z", "s4", "str"),
                p("display", "w", "s5", "str"),
                p(
                    "concatStrings",
                    "[s1, \" \", s2, \" \", s3, \" \", s4, \" \", s5]",
                    "s",
                    "str",
                ),
            ],
        ),
        // A loop whose numbers start small and end up blocks: fib 100.
        check(
            "354224848179261915075",
            vec![
                p("toBig", "0", "a", "ptr"),
                p("toBig", "1", "b", "ptr"),
                call("t:M/fib", "100, a, b", "f", "ptr"),
                shown("f"),
            ],
        ),
    ]
}

/// What each check gave, against what it should.
#[test]
fn bigints_either_side_of_the_small_form() {
    let checks = checks();
    let (out, err, ok) = run("checks", &program(&checks));
    assert!(ok, "{err}");
    let got: Vec<&str> = out.lines().collect();
    assert_eq!(got.len(), checks.len(), "{out}");
    let wrong: Vec<String> = checks
        .iter()
        .zip(&got)
        .enumerate()
        .filter(|(_, (c, g))| c.want != **g)
        .map(|(i, (c, g))| format!("check {i}: got {g}, want {}", c.want))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A `BigInt` hashes as the `Int` of the same value does, in either form --
/// `cut_rt::num::hash_into`, which every backend shares.
#[test]
fn a_bigint_hashes_as_the_int_it_equals() {
    let values = [
        "0",
        "5",
        "-5",
        A,
        B,
        MIN,
        "-2305843009213693953",
        "4611686018427387904",
        "9223372036854775807",
        "-9223372036854775808",
    ];
    let checks: Vec<Check> = values
        .iter()
        .map(|v| {
            check(
                "True",
                vec![
                    p("toBig", v, "a", "ptr"),
                    p("hash", "a", "h", "i64"),
                    give(v, "n", "i64"),
                    p("hash", "n", "g", "i64"),
                    p("eq", "h, g", "e", "bool"),
                    p("display", "e", "s", "str"),
                ],
            )
        })
        .collect();
    let (out, err, ok) = run("hash", &program(&checks));
    assert!(ok, "{err}");
    assert_eq!(out.lines().collect::<Vec<_>>(), vec!["True"; values.len()]);
}

/// Dividing a small one by zero fails as dividing a block does.
#[test]
fn dividing_a_small_bigint_by_zero_fails() {
    for (op, msg) in [("div", "division by zero"), ("mod", "modulo by zero")] {
        let checks = vec![check(
            "",
            vec![
                p("toBig", "7", "a", "ptr"),
                p("toBig", "0", "z", "ptr"),
                p(op, "a, z", "b", "ptr"),
                shown("b"),
            ],
        )];
        let (_, err, ok) = run(op, &program(&checks));
        assert!(!ok, "{op} by zero succeeded");
        assert!(err.contains(msg), "{op}: {err}");
    }
}

/// Arithmetic and comparison of small `BigInt`s are done inline: a loop of
/// them calls the runtime for none of it, and makes no block.
#[test]
fn small_bigint_arithmetic_is_inline() {
    let cut = "cut 0
entry t:M/main
answer str

def t:M/count (n: ptr, acc: ptr; k: ptr) ! {} =
  prim eq(n, 0; μ̃ u1: unit.
    prim lt(n, acc; μ̃ b: bool.
      prim if(b; μ̃ u3: unit.
        prim sub(n, 1; μ̃ m: ptr.
          prim mul(n, 2; μ̃ d: ptr.
            prim div(d, 2; μ̃ e: ptr.
              prim add(acc, e; μ̃ a: ptr.
                t:M/count(m, a; k))))), μ̃ u4: unit.
        prim sub(n, 1; μ̃ m: ptr.
          prim add(acc, n; μ̃ a: ptr.
            t:M/count(m, a; k))))), μ̃ u2: unit.
    <acc | k>)

def t:M/main (; k: ptr) =
  prim toBig(100000; μ̃ n: ptr.
    prim toBig(0; μ̃ z: ptr.
      t:M/count(n, z; μ̃ r: ptr.
        prim toInt(r; μ̃ i: i64.
          prim display(i; k)))))
";
    let dir = scratch::scratch!("silo-bigints-inline-{}", std::process::id());
    let file = dir.join("Count.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .env("SILO_PRIMS", "1")
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "5000050000");
    let called: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("aot:"))
        .filter(|l| {
            let p = l.split_whitespace().nth(1).unwrap_or("");
            ["Add", "Sub", "Mul", "Div", "Eq", "Lt", "ToInt", "ToBig"].contains(&p)
                || l.contains("kind 5")
        })
        .collect();
    assert!(called.is_empty(), "called the runtime: {called:?}");
}

/// A number of up to about 2^125, as a `BigInt`, in steps binding `name`:
/// `toBig` of it where it is an `Int`, and otherwise built up from `Int`s
/// by the arithmetic under test.
fn make(v: i128, name: &str, steps: &mut Vec<(String, &'static str)>) {
    if let Ok(n) = i64::try_from(v) {
        steps.push(p("toBig", &n.to_string(), name, "ptr"));
        return;
    }
    let (q, r) = (v.div_euclid(1 << 62), v.rem_euclid(1 << 62));
    let q = i64::try_from(q).expect("within 2^125");
    steps.push(p("toBig", &q.to_string(), &format!("{name}q"), "ptr"));
    steps.push(p(
        "mul",
        &format!("{name}q, 4611686018427387904"),
        &format!("{name}m"),
        "ptr",
    ));
    steps.push(p("add", &format!("{name}m, {r}"), name, "ptr"));
}

/// Numbers either side of every line the small form and `Int` draw, and
/// some past them.
const EDGES: [i128; 22] = [
    0,
    1,
    -1,
    2,
    3,
    -7,
    (1 << 31) - 1,
    1 << 31,
    3_037_000_499,
    (1 << 61) - 2,
    (1 << 61) - 1,
    1 << 61,
    (1 << 61) + 1,
    -(1 << 61),
    -(1 << 61) - 1,
    (1 << 62) - 1,
    1 << 62,
    i64::MAX as i128,
    i64::MIN as i128,
    1 << 63,
    1 << 64,
    -(1 << 90) + 12345,
];

/// Every primitive done inline on small `BigInt`s, on pairs of numbers at
/// and around the edges of the small form -- both `BigInt`s, a `BigInt` and
/// an `Int` literal either way round, a `BigInt` and an `Int` that is not a
/// literal -- against the same arithmetic in `i128`.
#[test]
fn bigint_arithmetic_agrees_with_i128() {
    // A small generator of our own, so that every run checks the same pairs.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut pick = |next: &mut dyn FnMut() -> u64| -> i128 {
        let e = EDGES[(next() % EDGES.len() as u64) as usize];
        match next() % 4 {
            0 => e,
            1 => e + (next() % 5) as i128 - 2,
            2 => -e,
            _ => (next() as i64 >> (next() % 64)) as i128,
        }
    };
    let mut pairs: Vec<(i128, i128)> = Vec::new();
    for &a in &EDGES {
        for &b in &[
            0,
            1,
            -1,
            2,
            (1 << 61) - 1,
            -(1 << 61),
            1 << 61,
            i64::MAX as i128,
        ] {
            pairs.push((a, b));
            pairs.push((b, a));
        }
    }
    for _ in 0..200 {
        pairs.push((pick(&mut next), pick(&mut next)));
    }
    let show = |b: bool| if b { "True" } else { "False" }.to_string();
    let mut all = Vec::new();
    for (a, b) in pairs {
        let mut steps = Vec::new();
        make(a, "a", &mut steps);
        make(b, "b", &mut steps);
        let mut out: Vec<String> = Vec::new();
        let mut want: Vec<String> = Vec::new();
        let mut at = 0;
        let mut name = |steps: &mut Vec<_>, op: &str, args: String, rep: &str| {
            at += 1;
            let r = format!("r{at}");
            steps.push(p(op, &args, &r, rep));
            steps.push(p("display", &r, &format!("s{at}"), "str"));
            out.push(format!("s{at}"));
        };
        // The operand pairs: both `BigInt`s, and an `Int` either side where
        // one of them is one.
        let mut forms = vec![("a".to_string(), "b".to_string())];
        if let Ok(y) = i64::try_from(b) {
            forms.push(("a".to_string(), y.to_string()));
            steps.push(give(&y.to_string(), "bi", "i64"));
            forms.push(("a".to_string(), "bi".to_string()));
        }
        if let Ok(x) = i64::try_from(a) {
            forms.push((x.to_string(), "b".to_string()));
        }
        for (x, y) in &forms {
            let arith = [
                ("add", a.checked_add(b)),
                ("sub", a.checked_sub(b)),
                ("mul", a.checked_mul(b)),
                ("div", (b != 0).then(|| a / b)),
                ("mod", (b != 0).then(|| a % b)),
            ];
            for (op, r) in arith {
                if let Some(r) = r {
                    name(&mut steps, op, format!("{x}, {y}"), "ptr");
                    want.push(r.to_string());
                }
            }
            let cmps = [
                ("eq", a == b),
                ("ne", a != b),
                ("lt", a < b),
                ("gt", a > b),
                ("le", a <= b),
                ("ge", a >= b),
            ];
            for (op, r) in cmps {
                name(&mut steps, op, format!("{x}, {y}"), "bool");
                want.push(show(r));
            }
        }
        name(&mut steps, "neg", "a".to_string(), "ptr");
        want.push((-a).to_string());
        name(&mut steps, "toInt", "a".to_string(), "i64");
        want.push((a as i64).to_string());
        steps.push(call("t:M/less", "a, b", "sl", "str"));
        out.push("sl".to_string());
        want.push(if a < b { "yes" } else { "no" }.to_string());
        steps.push(call("t:M/isZero", "a", "sz", "str"));
        out.push("sz".to_string());
        want.push(if a == 0 { "yes" } else { "no" }.to_string());
        let list = out.join(", \" \", ");
        steps.push(p("concatStrings", &format!("[{list}]"), "s", "str"));
        all.push((a, b, steps, want.join(" ")));
    }
    for (chunk, group) in all.chunks(60).enumerate() {
        let checks: Vec<Check> = group
            .iter()
            .map(|(_, _, steps, _)| Check {
                steps: steps.clone(),
                want: "",
            })
            .collect();
        let (out, err, ok) = run(&format!("i128-{chunk}"), &program(&checks));
        assert!(ok, "{err}");
        let got: Vec<&str> = out.lines().collect();
        assert_eq!(got.len(), group.len(), "{out}");
        for ((a, b, _, want), got) in group.iter().zip(got) {
            assert_eq!(got, want, "a = {a}, b = {b}");
        }
    }
}
