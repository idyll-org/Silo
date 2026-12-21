//! **Profile-guided builds**: what a run of a program did, for the next
//! build of it to be laid out for.
//!
//! A build ahead of time knows nothing of which branches a program takes and
//! which calls it makes most; a run does. clang's IR profile-guided
//! optimisation keeps that: a build with `--profile-generate` counts, in
//! every function of the program, how often each edge of it is taken, and
//! writes the counts out when the program exits (`*.profraw`, where
//! `LLVM_PROFILE_FILE` says); `llvm-profdata merge` makes one profile of
//! those (`*.profdata`); and a build with `--profile-use` hands it to clang,
//! which inlines, lays out blocks and splits hot from cold by it.
//!
//! `silo run --train FILE` does the three at once: it builds the program
//! counted (under `instrumented/`, beside the ordinary build, so that the
//! two never share an object), runs it, and merges what the run wrote into
//! `FILE`. `silo build --profile-use FILE` (and `run`) is then guided by it.
//!
//! A profile names functions by a hash of their shape, so one of an older
//! build still guides the functions that have not changed since, and clang
//! leaves the rest unguided. It is used all the same, and said to be of an
//! older build: beside it, `FILE.of` names the program it was made from (a
//! hash of the LLVM IR the counted build compiled), which a build compares
//! with its own.
//!
//! Only the program's own code is counted and guided: the runtime library is
//! compiled once, with `silo` itself.

use std::path::{Path, PathBuf};
use std::process::Command;

/// How a build uses a profile of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Pgo {
    /// It does not: an ordinary build.
    #[default]
    Off,
    /// It counts what the program does, for a profile: `--profile-generate`.
    Generate,
    /// It is guided by the profile at this path: `--profile-use`.
    Use(Profile),
}

/// A merged profile, as a build is guided by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Where it is, from the root: clang is run in another directory.
    pub path: PathBuf,
    /// A hash of its bytes: an executable guided by one profile is not the
    /// one guided by another.
    pub print: u64,
}

impl Pgo {
    /// The profile at `path`, to guide a build by: an error if there is none.
    pub fn using(path: &Path) -> Result<Pgo, String> {
        let bytes = std::fs::read(path).map_err(|e| {
            format!(
                "could not read the profile {}: {e} (`silo run --train {}` makes one)",
                path.display(),
                path.display()
            )
        })?;
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        Ok(Pgo::Use(Profile {
            path,
            print: fnv(bytes.iter().copied()),
        }))
    }

    /// What tells a build made this way from a build made another way, for
    /// the hashes that say whether an executable or an object is still the
    /// one wanted.
    pub fn key(&self) -> Vec<u8> {
        match self {
            Pgo::Off => Vec::new(),
            Pgo::Generate => b"profile-generate".to_vec(),
            Pgo::Use(p) => {
                let mut key = b"profile-use ".to_vec();
                key.extend(p.print.to_le_bytes());
                key
            }
        }
    }

    /// What clang is told when it compiles a unit.
    pub fn compile_flags(&self) -> Vec<String> {
        match self {
            Pgo::Off => Vec::new(),
            Pgo::Generate => vec!["-fprofile-generate".into()],
            Pgo::Use(p) => vec![
                format!("-fprofile-use={}", p.path.display()),
                // A profile of an older build guides what is still there; the
                // rest is clang's to leave unguided, quietly.
                "-Wno-profile-instr-out-of-date".into(),
                "-Wno-profile-instr-unprofiled".into(),
                "-Wno-profile-instr-missing".into(),
                "-Wno-backend-plugin".into(),
            ],
        }
    }

    /// What clang is told when it links: a counted program links the
    /// profile runtime, which writes the counts out at exit.
    pub fn link_flags(&self) -> Vec<String> {
        match self {
            Pgo::Generate => vec!["-fprofile-generate".into()],
            _ => Vec::new(),
        }
    }
}

/// FNV-1a.
pub fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The file beside a counted executable, or a profile, that names the
/// program it is of.
pub fn source_file(of: &Path) -> PathBuf {
    let mut name = of.as_os_str().to_owned();
    name.push(".of");
    PathBuf::from(name)
}

/// What names the program a counted executable was built of, as written
/// beside it, or beside a profile made of it.
pub fn source_of(of: &Path) -> Option<String> {
    std::fs::read_to_string(source_file(of))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `llvm-profdata`, to merge what a run wrote: what `SILO_PROFDATA` names;
/// else the one beside the clang that compiles (a profile must be merged by
/// the LLVM that wrote it); else, on macOS, Xcode's; else the one on the path.
fn profdata(clang: &str) -> Vec<(String, Vec<String>)> {
    let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
    let mut tries = Vec::new();
    if let Some(set) = std::env::var("SILO_PROFDATA")
        .ok()
        .filter(|s| !s.is_empty())
    {
        return vec![(set, Vec::new())];
    }
    if let Some(found) = on_path(clang) {
        // `/usr/bin/clang` is often a link to `/usr/lib/llvm-18/bin/clang`,
        // whose LLVM is the one beside it.
        for at in [std::fs::canonicalize(&found).ok(), Some(found)]
            .into_iter()
            .flatten()
        {
            if let Some(dir) = at.parent() {
                let beside = dir.join(exe("llvm-profdata"));
                if beside.is_file() {
                    tries.push((beside.to_string_lossy().into_owned(), Vec::new()));
                }
            }
        }
    }
    if cfg!(target_os = "macos") {
        tries.push(("xcrun".into(), vec!["llvm-profdata".into()]));
    }
    tries.push(("llvm-profdata".into(), Vec::new()));
    tries
}

/// Where `program` is: itself, if it names a file; else the first of that
/// name on the path.
fn on_path(program: &str) -> Option<PathBuf> {
    let named = Path::new(program);
    if named.components().count() > 1 {
        return named.is_file().then(|| named.to_path_buf());
    }
    let exe = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&exe))
        .find(|p| p.is_file())
}

/// Merge the raw profiles in `raw` into the profile `to`, with the
/// `llvm-profdata` of the LLVM `clang` is.
pub fn merge(clang: &str, raw: &[PathBuf], to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    let mut last = String::new();
    for (tool, pre) in profdata(clang) {
        let out = Command::new(&tool)
            .args(&pre)
            .arg("merge")
            .arg("-o")
            .arg(to)
            .args(raw)
            .output();
        match out {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => {
                return Err(format!(
                    "{tool} could not merge the run's profile:\n{}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            Err(e) => last = format!("could not run {tool}: {e}"),
        }
    }
    Err(format!(
        "{last} -- a profile is merged with llvm-profdata, from the LLVM clang is \
         (or SILO_PROFDATA)"
    ))
}

/// The raw profiles a run left in `dir`.
pub fn raw_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "profraw"))
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_of_each_kind_is_told_apart() {
        let a = Pgo::Use(Profile {
            path: "a".into(),
            print: 1,
        });
        let b = Pgo::Use(Profile {
            path: "a".into(),
            print: 2,
        });
        let keys = [Pgo::Off.key(), Pgo::Generate.key(), a.key(), b.key()];
        for (i, x) in keys.iter().enumerate() {
            for y in &keys[i + 1..] {
                assert_ne!(x, y);
            }
        }
        assert!(
            Pgo::Off.key().is_empty(),
            "an ordinary build keeps its hashes"
        );
    }

    #[test]
    fn a_profile_is_needed_to_be_guided_by_one() {
        let e = Pgo::using(Path::new("/nowhere/at/all.profdata")).unwrap_err();
        assert!(e.contains("silo run --train"), "{e}");
    }

    #[test]
    fn what_a_profile_is_of_is_written_beside_it() {
        assert_eq!(
            source_file(Path::new("t/p.profdata")),
            PathBuf::from("t/p.profdata.of")
        );
    }
}
