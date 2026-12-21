//! Idyll's Cut corpus, run by `silo`: every program in `tests/corpus/`,
//! against what its `.expect` says -- what the reference interpreter gave. A build says what it is doing on standard error, which is not
//! looked at.
//!
//! Each program is `NAME.cut` and `NAME.expect`: the expect file's `prints:`
//! lines, each with a newline, then its `answer:` text with none, are the
//! program's standard output, and `exit:` its status. A program whose expect
//! file says `nondeterministic` -- it rolls dice or reads the clock -- is held
//! to its status alone. The corpus is Idyll's (`cut-corpus/` there), copied
//! here by `scripts/corpus.sh`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Expect {
    output: String,
    status: i32,
    nondeterministic: bool,
}

fn expect(text: &str) -> Expect {
    let mut prints = String::new();
    let mut answer = String::new();
    let mut status = 0;
    let mut nondeterministic = false;
    for line in text.lines() {
        if line.trim() == "nondeterministic" {
            nondeterministic = true;
        }
        if let Some(rest) = line.strip_prefix("prints:") {
            prints.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            prints.push('\n');
        } else if let Some(rest) = line.strip_prefix("answer:") {
            answer = rest.strip_prefix(' ').unwrap_or(rest).to_string();
        } else if let Some(rest) = line.strip_prefix("exit:") {
            status = rest.trim().parse().unwrap_or(-1);
        }
    }
    Expect {
        output: prints + &answer,
        status,
        nondeterministic,
    }
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus")
}

/// Every program of `group`, copied into a scratch directory so that the
/// images a run keeps beside each are not left in the checkout.
fn run_group(group: &str) {
    let from = corpus().join(group);
    let dir = scratch::scratch!("silo-corpus-{group}-{}", std::process::id());
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&from)
        .unwrap_or_else(|e| panic!("{}: {e}", from.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "cut"))
        .collect();
    programs.sort();
    assert!(!programs.is_empty(), "no programs in {}", from.display());
    // Each is compiled by LLVM and linked, which is most of a second: as
    // many at once as there are cores, each in a directory of its own.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(program) = programs.get(i) else {
                        return;
                    };
                    if let Some(failed) = run_one(program, &dir.join(i.to_string())) {
                        failures
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .push(failed);
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap_or_else(|p| p.into_inner());
    failures.sort();
    assert!(
        failures.is_empty(),
        "{} of {} failed:\n{}",
        failures.len(),
        programs.len(),
        failures.join("\n")
    );
}

#[test]
fn pure_programs_answer_as_the_reference_interpreter_does() {
    run_group("pure");
}

#[test]
fn programs_of_the_world_answer_as_the_reference_interpreter_does() {
    run_group("world");
}

#[test]
fn programs_with_handlers_answer_as_the_reference_interpreter_does() {
    run_group("handlers");
}

/// Run `program` in `dir`, and say how it went wrong, if it did.
fn run_one(program: &Path, dir: &Path) -> Option<String> {
    std::fs::create_dir_all(dir).expect("a directory");
    let name = program.file_name().expect("a file");
    let cut = dir.join(name);
    std::fs::copy(program, &cut).expect("copied");
    let want =
        expect(&std::fs::read_to_string(program.with_extension("expect")).expect("an expect file"));
    let out = Command::new(env!("CARGO_BIN_EXE_silo"))
        .arg("run")
        .arg(&cut)
        .stdin(Stdio::null())
        .output()
        .expect("silo runs");
    let got = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let status = out.status.code().unwrap_or(-1);
    if status != want.status || (!want.nondeterministic && got != want.output) {
        return Some(format!(
            "{}: status {status} (wanted {}), printed {got:?} (wanted {:?}); {}",
            name.to_string_lossy(),
            want.status,
            want.output,
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .rfind(|l| !l.trim().is_empty())
                .unwrap_or("")
        ));
    }
    None
}
