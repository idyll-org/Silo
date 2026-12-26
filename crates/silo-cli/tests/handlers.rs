//! What a `handle` leaves on the stack once it is done: nothing.
//!
//! The corpus holds each answer to what the reference interpreter gave, and
//! its programs are small. These loop until a frame left behind at each turn
//! would have used up `main`'s gigabyte.

use std::process::{Command, Stdio};

/// Run `cut`, and answer what it prints; panics if it does not end well.
fn run(name: &str, cut: &str) -> String {
    let dir = scratch::scratch!("silo-handlers-{name}-{}", std::process::id());
    let file = dir.join("Loop.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    assert!(
        out.status.success(),
        "{name}: {}; {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// `go n acc = go (n - 1) (acc + handled)`, eight million times over, where
/// `handled` runs `body` under a handler whose clause does `clause`. It
/// answers `want` if that is what comes of it.
fn looped(body: &str, clause: &str, want: &str) -> String {
    format!(
        "cut 0
entry a:M/main
answer str

effect a:M/Ask {{ ask(i64) -> i64 }}

def a:M/handled (; k_1: ptr) ! {{}} =
  handle {{
    a:M/Ask.ask(n_2: i64; r_3: ptr, k_4: ptr) =>
      {clause};
    return(x_5: i64; k_6: ptr) =>
      <x_5 | k_6>
  }} in μ b_7.
    {body}
  ; k_1

def a:M/go (n_8: i64, acc_9: i64; k_10: ptr) ! {{}} =
  prim le(n_8, 0; μ̃ v_11: bool.
    prim if(v_11; μ̃ u_12: unit.
      prim sub(n_8, 1; μ̃ v_13: i64.
        a:M/handled(; μ̃ v_14: i64.
          prim add(acc_9, v_14; μ̃ v_15: i64.
            a:M/go(v_13, v_15; k_10)))), μ̃ u_16: unit.
      <acc_9 | k_10>))

def a:M/main (; k_17: ptr) =
  a:M/go(8000000, 0; μ̃ v_19: i64.
    prim eq(v_19, {want}; μ̃ v_20: bool.
      prim if(v_20; μ̃ u_21: unit.
        <\"another\" | k_17>, μ̃ u_22: unit.
        <\"{want}\" | k_17>)))
"
    )
}

/// What follows a `handle` was once run from inside the runtime's own frame
/// for it, so a loop with a `handle` in it went one frame deeper at each turn,
/// and a program that had handled some three and a half million times
/// overflowed its stack.
#[test]
fn a_loop_that_handles_at_each_turn_stays_where_it_is() {
    let perform = "perform a:M/Ask.ask(1; b_7)";
    let resume = "prim add(n_2, 1; μ̃ v_18: i64. <r_3 | resume(v_18; k_4)>)";
    for (name, body, clause, want) in [
        ("nothing-performed", "<1 | b_7>", resume, "8000000"),
        ("resumed", perform, resume, "16000000"),
        ("not-resumed", perform, "<3 | k_4>", "24000000"),
    ] {
        assert_eq!(run(name, &looped(body, clause, want)), want, "{name}");
    }
}
