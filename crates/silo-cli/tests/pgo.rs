//! Profile-guided builds (`src/pgo.rs`): a training run makes a profile, a
//! build guided by it runs as the program does, and says it was guided.
//!
//! Counting needs clang's profile runtime and `llvm-profdata`, which not every
//! clang is installed with: where the training run cannot link or merge for
//! want of them, this says so and checks nothing more.

use std::path::{Path, PathBuf};
use std::process::Command;

fn program() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/pure/handwritten-0000.cut")
}

fn silo(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_silo"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("silo runs")
}

/// Whether `stderr` says this machine's clang cannot count a program at all.
fn cannot_count(stderr: &str) -> bool {
    ["clang_rt.profile", "llvm-profdata", "SILO_PROFDATA"]
        .iter()
        .any(|w| stderr.contains(w))
}

#[test]
fn a_trained_profile_guides_a_build_of_the_same_program() {
    let dir = scratch::scratch!("silo-pgo-{}", std::process::id());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(program(), dir.join("p.cut")).unwrap();

    let plain = silo(&dir, &["run", "p.cut"]);
    assert!(
        plain.status.success(),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );

    let trained = silo(&dir, &["run", "--train", "p.profdata", "p.cut"]);
    let said = String::from_utf8_lossy(&trained.stderr);
    if !trained.status.success() && cannot_count(&said) {
        eprintln!("skipped: this clang cannot count a program:\n{said}");
        return;
    }
    assert!(trained.status.success(), "{said}");
    assert_eq!(
        trained.stdout, plain.stdout,
        "a counted run is the same program"
    );
    assert!(said.contains("Trained"), "{said}");
    assert!(dir.join("p.profdata").is_file());
    assert!(dir.join("p.profdata.of").is_file());
    // The counted build is apart from the ordinary one.
    assert!(dir.join("target/release/native/silo/instrumented").is_dir());

    let guided = silo(&dir, &["run", "--profile-use", "p.profdata", "p.cut"]);
    let said = String::from_utf8_lossy(&guided.stderr);
    assert!(guided.status.success(), "{said}");
    assert_eq!(
        guided.stdout, plain.stdout,
        "a guided build is the same program"
    );
    assert!(said.contains("Guided by"), "{said}");
    assert!(!said.contains("older build"), "{said}");
}

#[test]
fn a_build_cannot_be_guided_by_a_profile_that_is_not_there() {
    let dir = scratch::scratch!("silo-pgo-none-{}", std::process::id());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(program(), dir.join("p.cut")).unwrap();
    let out = silo(&dir, &["build", "--profile-use", "none.profdata", "p.cut"]);
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("silo run --train"), "{said}");
}
