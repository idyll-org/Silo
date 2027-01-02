//! A block's count is how many references it has and nothing else: what
//! says a block lives inside a compact region is a bit of its own, so an
//! ordinary block may be shared as often as a program likes.
//!
//! The count once said both. Any count past `REGION_FLOOR` (2^29) was taken
//! for a block inside a region, so an ordinary block shared that often --
//! a mutable array of 2^29 + 4 references to one list -- had its sharing and
//! erasing passed on to a "region" read from the word before the block, which
//! is whatever the heap had there.

use std::process::{Command, Stdio};

/// Run `cut` under `silo`, with `env` set, and answer what it printed and
/// what it said on the way; panics if it does not end well.
fn run(name: &str, cut: &str, env: &[(&str, &str)]) -> (String, String) {
    let dir = scratch::scratch!("silo-counts-{name}-{}", std::process::id());
    let file = dir.join("Counts.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .envs(env.iter().copied())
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

/// A list of two, `1 :: 2 :: Nil`, put into a mutable array `copies` times,
/// one element read back and summed. With `compacted`, the program also
/// makes a compact, so the emitted counting helpers ask about regions too
/// (`silo_llvm::emit`'s `makes_regions`), not only the runtime's.
fn shared(copies: u64, compacted: bool) -> String {
    let (open, close) = if compacted {
        ("  prim compact(1; μ̃ c_15: ptr.\n", ")")
    } else {
        ("", "")
    };
    format!(
        "cut 0
entry a:M/main
answer str

data a:M/List {{ Nil; Cons(i64, ptr) }}

def a:M/main (; k_1: ptr) =
{open}  <a:M/List.Nil | μ̃ e_2: ptr.
  <a:M/List.Cons(2, e_2) | μ̃ t_3: ptr.
  <a:M/List.Cons(1, t_3) | μ̃ l_4: ptr.
    prim stNewArray({copies}, l_4; μ̃ m_5: ptr.
      prim stGetArray(m_5, 0; μ̃ x_6: ptr.
        <x_6 | case {{
          a:M/List.Nil => <\"empty\" | k_1>;
          a:M/List.Cons(h_7: i64, r_8: ptr) =>
            <r_8 | case {{
              a:M/List.Nil => <\"short\" | k_1>;
              a:M/List.Cons(h_9: i64, s_10: ptr) =>
                prim add(h_7, h_9; μ̃ v_11: i64.
                  prim eq(v_11, 3; μ̃ v_12: bool.
                    prim if(v_12; μ̃ u_13: unit.
                      <\"another sum\" | k_1>, μ̃ u_14: unit.
                      <\"read\" | k_1>)))
            }}>
        }}>))>>>{close}
"
    )
}

/// 2^29 + 4 references to one list -- the count went past `REGION_FLOOR`,
/// was read as a block inside a region, and the program crashed or wrote
/// through a pointer made of its neighbour's memory.
///
/// About 4.3 GB: run it with `cargo test -p silo-cli --test counts --
/// --ignored`, one at a time (`--test-threads 1`) on a machine with less than
/// 10 GB.
#[test]
#[ignore = "holds 2^29 references: about 4.3 GB"]
fn an_ordinary_block_shared_past_the_region_floor_stays_ordinary() {
    let copies = (1u64 << 29) + 4;
    for compacted in [false, true] {
        let (out, _) = run(
            &format!("past-floor-{compacted}"),
            &shared(copies, compacted),
            &[],
        );
        assert_eq!(out, "read", "compacted: {compacted}");
    }
}

/// The same program at a size every machine runs: the shape of it is right,
/// whatever the count.
#[test]
fn an_ordinary_block_shared_a_thousand_times() {
    for compacted in [false, true] {
        let (out, _) = run(
            &format!("thousand-{compacted}"),
            &shared(1000, compacted),
            &[],
        );
        assert_eq!(out, "read", "compacted: {compacted}");
    }
}

/// A value read out of a compact, shared and erased a thousand times over --
/// by the runtime (`stNewArray`'s copies) and by the emitted helpers (the read
/// and the match) -- still tells its region every time, and the region goes
/// when the last reference into it does.
#[test]
fn a_value_in_a_region_still_tells_its_region() {
    let cut = "cut 0
entry a:M/main
answer str

data a:M/List { Nil; Cons(i64, ptr) }

def a:M/main (; k_1: ptr) =
  <a:M/List.Nil | μ̃ e_2: ptr.
  <a:M/List.Cons(2, e_2) | μ̃ t_3: ptr.
  <a:M/List.Cons(1, t_3) | μ̃ l_4: ptr.
    prim compact(l_4; μ̃ c_5: ptr.
      prim getCompact(c_5; μ̃ y_6: ptr.
        prim stNewArray(1000, y_6; μ̃ m_7: ptr.
          prim stGetArray(m_7, 999; μ̃ x_8: ptr.
            <x_8 | case {
              a:M/List.Nil => <\"empty\" | k_1>;
              a:M/List.Cons(h_9: i64, r_10: ptr) =>
                <r_10 | case {
                  a:M/List.Nil => <\"short\" | k_1>;
                  a:M/List.Cons(h_11: i64, s_12: ptr) =>
                    prim add(h_9, h_11; μ̃ v_13: i64.
                      prim eq(v_13, 3; μ̃ v_14: bool.
                        prim if(v_14; μ̃ u_15: unit.
                          <\"another sum\" | k_1>, μ̃ u_16: unit.
                          <\"read\" | k_1>)))
                }>
            }>))))>>>
";
    let (out, said) = run("region", cut, &[("SILO_LEAKS", "1")]);
    assert_eq!(out, "read");
    assert!(
        said.contains("aot: 0 regions live at exit"),
        "the region outlived its references: {said}"
    );
}
