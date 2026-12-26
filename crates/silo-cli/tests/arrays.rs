//! What a program that makes one big array after another holds: about as much
//! as it uses, and not every array it is done with.

use std::process::{Command, Stdio};

/// Push `item` onto an array `turns` times, reading the old array after each
/// push, so that every push has to copy it.
fn copied(item: &str, turns: u32) -> String {
    format!(
        "cut 0
entry a:M/main
answer str

def a:M/go (n_1: i64, a_2: ptr; k_3: ptr) ! {{}} =
  prim le(n_1, 0; μ̃ v_4: bool.
    prim if(v_4; μ̃ u_5: unit.
      <{item} | μ̃ v_6: {}.
        prim arrayPush(a_2, v_6; μ̃ v_7: ptr.
          prim arrayLen(a_2; μ̃ v_8: i64.
            prim sub(n_1, 1; μ̃ v_9: i64.
              a:M/go(v_9, v_7; k_3))))>, μ̃ u_10: unit.
      <a_2 | k_3>))

def a:M/main (; k_11: ptr) =
  <[] | μ̃ v_12: ptr.
    a:M/go({turns}, v_12; μ̃ v_13: ptr.
      prim arrayLen(v_13; μ̃ v_14: i64.
        prim eq(v_14, {turns}; μ̃ v_15: bool.
          prim if(v_15; μ̃ u_16: unit.
            <\"another length\" | k_11>, μ̃ u_17: unit.
            <\"as long\" | k_11>))))>
",
        if item.starts_with('"') { "str" } else { "i64" }
    )
}

/// The most megabytes the heaps of `cut` had from the system as it ran.
fn most(name: &str, cut: &str) -> usize {
    let dir = scratch::scratch!("silo-arrays-{name}-{}", std::process::id());
    let file = dir.join("Arrays.cut");
    std::fs::write(&file, cut).expect("written");
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&file)
        .env("SILO_MEMORY", "1")
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}: {}; {said}", out.status);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "as long");
    said.lines()
        .filter_map(|l| l.split_once("heaps ")?.1.split_once(" MB")?.0.parse().ok())
        .max()
        .unwrap_or(0)
}

/// A dead array was once erased sixty-four elements for each block made,
/// however big that block was: copied at every turn, an array of thirty
/// thousand left them all behind, some gigabytes.
#[test]
fn arrays_that_are_done_with_are_not_kept() {
    for (name, item) in [("numbers", "7"), ("strings", "\"seven\"")] {
        let mb = most(name, &copied(item, 30_000));
        assert!(mb < 64, "{name}: {mb} MB");
    }
}
