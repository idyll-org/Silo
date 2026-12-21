//! A program of Cut -- the IR a front end hands the back end, `docs/CUT.md`
//! in Glade's repository -- read, lowered to AxCut and built for Silo: what
//! `silo run`, `silo build` and `silo emit` do.

use std::path::{Path, PathBuf};

use crate::aot;
use crate::artifacts::Profile;
use cut_rt::OptLevel;

/// The program in the file at `path`, as it is run: read, and what is there
/// only for a debugger taken off (`cut::strip`) -- so that a build of a
/// program written to be debugged compiles to what it would have without.
fn read_to_run(path: &Path) -> Result<cut::Program, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut program = cut::parse(&text).map_err(|e| format!("{}:{e}", path.display()))?;
    cut::strip::program(&mut program);
    Ok(program)
}

/// The program in the file at `path`, lowered to run: read, and refused with
/// why where it does not read or is not lowered yet.
pub fn lowered(path: &Path) -> Result<axcut::Program, String> {
    let program = read_to_run(path)?;
    let lowered =
        cut::lower::executable(&program).map_err(|e| format!("{}: {e}", path.display()))?;
    // `IDYLL_DUMP_AXCUT=1`: every definition's AxCut on stderr.
    if std::env::var_os("IDYLL_DUMP_AXCUT").is_some() {
        for d in &lowered.defs {
            eprintln!("-- {} (L{})\n{}", d.name, d.label.0, d.block);
        }
    }
    Ok(lowered)
}

/// What `silo emit` prints of the program at `path`: `inlined`, the Cut it is
/// lowered from once its small definitions are inlined (`cut::inline`) and
/// its calls under a constructor made tail calls (`cut::trmc`); `axcut`, each
/// definition it is lowered to, under a line naming it; or `llvm`, the LLVM
/// IR a build of it for `target` compiles -- each unit, after the first,
/// under a line naming it. A view of the back end's, for a front end's tools
/// to show: its form is not a contract.
pub fn emitted(path: &Path, what: &str, target: aot::Target) -> Result<String, String> {
    use std::fmt::Write;
    let mut out = String::new();
    match what {
        "inlined" => {
            let program = read_to_run(path)?;
            out = cut::print::program(&cut::lower::optimized(&program));
        }
        "axcut" => {
            for d in &lowered(path)?.defs {
                let _ = writeln!(out, "-- {} (L{})\n{}", d.name, d.label.0, d.block);
            }
        }
        "llvm" => {
            let program = lowered(path)?;
            let units = silo_llvm::with_cycles(aot::cycles()?, || {
                silo_llvm::compile_split(&program, silo_llvm::UNIT, target.call_conv())
            })
            .map_err(|e| format!("{}: {}", path.display(), e.msg))?;
            for (i, u) in units.iter().enumerate() {
                if i > 0 {
                    let _ = writeln!(out, "\n; ---- unit {} ----\n", u.name);
                }
                out.push_str(&u.text);
            }
        }
        other => {
            return Err(format!(
                "`{other}` is not what `silo emit` prints: `inlined`, `axcut` or `llvm`"
            ));
        }
    }
    Ok(out)
}

/// Where a build of a program puts what it makes, and the name it is made
/// under: beside the file, under `target/release`, named for it.
pub struct Place {
    /// The directory whose `target` it goes under.
    pub root: PathBuf,
    /// What the executable is named.
    pub name: String,
    /// Which profile's directory of `target` it goes in.
    pub profile: Profile,
}

impl Place {
    pub fn beside(path: &Path) -> Result<Place, String> {
        let root = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("a file with a name")?;
        Ok(Place {
            root: root.to_path_buf(),
            name: name.to_string(),
            profile: Profile::Release,
        })
    }
}

/// Build it -- LLVM's code, linked with the Silo runtime -- in `place`, for
/// `target`, and answer where the executable is, or for a program that
/// exports functions to C, the library of them.
pub fn build(
    path: &Path,
    place: &Place,
    opt: OptLevel,
    target: aot::Target,
    pgo: &crate::pgo::Pgo,
) -> Result<PathBuf, String> {
    aot::build_native_of(
        &place.root,
        place.profile,
        opt,
        &place.name,
        target,
        None,
        pgo,
        || lowered(path),
    )
}
