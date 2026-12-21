//! `silo`: build a program of Cut -- the IR Idyll lowers a program to -- into
//! a native executable on Silo, Idyll's release runtime, and run it.
//!
//! ```text
//! silo run program.cut [-- ARGS]     build it, and run the executable
//! silo build program.cut             build it, under target/release/native/silo/
//! silo emit llvm program.cut         what it is made into, as text
//!
//! silo run --train p.profdata program.cut   run it counted, and keep a profile
//! silo build --profile-use p.profdata program.cut   a build guided by it
//! ```
//!
//! What a front end needs of a runtime, and what `idyll run --release` runs:
//! the build says what it is doing on standard error, in lines that start
//! with a right-aligned verb (`   Lowering`, `    Linking`), and then the
//! program's output and exit status are its own. A failure of the program's
//! own is said bare on standard error with status 1; a program that does not
//! read or lower, or does not build, is said as `error: `, with status 1 too.

mod aot;
mod artifacts;
mod cache;
mod cut;
mod pgo;
mod status;

use clap::{Parser, Subcommand};
use cut_rt::OptLevel;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "silo",
    version = env!("SILO_VERSION"),
    about = "Builds a program of Cut into a native executable on Silo, Idyll's release runtime, and runs it",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build a program of Cut, and run the executable. A program that
    /// exports functions to C is built as a library of them, and not run.
    Run {
        /// The program, as the text `docs/CUT.md` in Glade's repository
        /// describes.
        #[arg(value_name = "FILE")]
        file: PathBuf,
        #[command(flatten)]
        build: BuildOptions,
        /// Build it counted, run it, and merge what the run did into a
        /// profile here, for `--profile-use` to guide a later build by.
        #[arg(long, value_name = "PROFILE", conflicts_with_all = ["profile_generate", "profile_use"])]
        train: Option<PathBuf>,
        /// What the program is given as its arguments.
        #[arg(last = true, value_name = "ARGS")]
        args: Vec<String>,
    },
    /// Build a program of Cut into an executable -- or, for one that exports
    /// functions to C, a library of them -- under `target/release/native/silo/`
    /// beside it, and say where.
    Build {
        #[arg(value_name = "FILE")]
        file: PathBuf,
        #[command(flatten)]
        build: BuildOptions,
    },
    /// Print what the program is made into, and build nothing: `inlined`, the
    /// Cut it is lowered from once its small definitions are inlined; `axcut`,
    /// the AxCut it is lowered to; or `llvm`, the LLVM IR a build of it
    /// compiles.
    Emit {
        #[arg(value_name = "WHAT", value_parser = ["inlined", "axcut", "llvm"])]
        what: String,
        #[arg(value_name = "FILE")]
        file: PathBuf,
        #[command(flatten)]
        build: BuildOptions,
        /// Write it to this file, rather than printing it.
        #[arg(short = 'o', long = "output", value_name = "FILE")]
        output: Option<PathBuf>,
    },
}

#[derive(clap::Args)]
struct BuildOptions {
    /// How hard the executable is optimised: 0, 1 or 2.
    #[arg(
        short = 'O',
        long = "opt-level",
        default_value = "2",
        value_name = "LEVEL"
    )]
    level: u8,
    /// What to build for: an architecture of this system, or a target triple
    /// for another, such as `aarch64-linux-android`. What is built for
    /// another system is built and not run.
    #[arg(long, value_name = "TARGET")]
    target: Option<String>,
    /// Build it counted: each run writes what it did to a raw profile, where
    /// `LLVM_PROFILE_FILE` says (`default.profraw` where it runs, else), for
    /// `llvm-profdata merge` to make a profile of. Built under
    /// `instrumented/`, beside the ordinary build.
    #[arg(long, conflicts_with = "profile_use")]
    profile_generate: bool,
    /// Guide the build by a profile of a run, which `--train`, or
    /// `llvm-profdata merge`, makes.
    #[arg(long, value_name = "PROFILE")]
    profile_use: Option<PathBuf>,
}

impl BuildOptions {
    fn level(&self) -> OptLevel {
        match self.level {
            0 => OptLevel::O0,
            1 => OptLevel::O1,
            _ => OptLevel::O2,
        }
    }

    fn pgo(&self) -> Result<pgo::Pgo, String> {
        match &self.profile_use {
            Some(at) => pgo::Pgo::using(at),
            None if self.profile_generate => Ok(pgo::Pgo::Generate),
            None => Ok(pgo::Pgo::Off),
        }
    }

    fn target(&self) -> Result<aot::Target, String> {
        match &self.target {
            Some(name) => aot::Target::named(name),
            None => aot::Target::host(),
        }
    }
}

/// Whether `path` is a library a build made, which there is nothing to run of.
fn is_library(path: &std::path::Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("dll" | "so" | "dylib" | "a")
    )
}

/// The stack the whole command runs on. Reading, inlining and lowering walk a
/// program's structure recursively, and a main thread's stack is 1 MB on
/// Windows: a deep enough program runs out of it and kills the process. This
/// is address space reserved, and committed only as deep as a program needs.
const STACK: usize = 256 << 20;

fn main() {
    let cli = Cli::parse();
    let run = std::thread::Builder::new()
        .name("main".into())
        .stack_size(STACK)
        .spawn(move || command(cli))
        .expect("the main thread starts");
    // A panic has said what it was already; the exit status is Rust's own.
    std::process::exit(run.join().unwrap_or(101));
}

/// `cli` run, and the status to leave with.
fn command(cli: Cli) -> i32 {
    status::enable();
    let code = match cli.cmd {
        Cmd::Run {
            file,
            build,
            train: Some(to),
            args,
        } => train(&file, &build, &to, &args),
        Cmd::Run {
            file, build, args, ..
        } => run(&file, &build, &args),
        Cmd::Build { file, build } => cut::Place::beside(&file).and_then(|place| {
            let target = build.target()?;
            let built = cut::build(&file, &place, build.level(), target, &build.pgo()?)?;
            status::status("Built", built.display().to_string());
            Ok(0)
        }),
        Cmd::Emit {
            what,
            file,
            build,
            output,
        } => build
            .target()
            .and_then(|target| cut::emitted(&file, &what, target))
            .and_then(|text| match &output {
                Some(to) => artifacts::write_text(to, &text).map(|()| 0),
                None => {
                    print!("{text}");
                    Ok(0)
                }
            }),
    };
    match code {
        Ok(code) => code,
        Err(e) => {
            status::error(e);
            1
        }
    }
}

/// `silo run`: build it, and run what was built with `args`, answering the
/// status to leave with.
fn run(file: &std::path::Path, build: &BuildOptions, args: &[String]) -> Result<i32, String> {
    let place = cut::Place::beside(file)?;
    let target = build.target()?;
    let exe = cut::build(file, &place, build.level(), target, &build.pgo()?)?;
    // A library is built, and there is nothing to run; nor is there for
    // another system.
    if is_library(&exe) || !target.is_host() {
        status::status("Built", exe.display().to_string());
        return Ok(0);
    }
    std::process::Command::new(&exe)
        .args(args)
        .status()
        .map(|s| status::exit_code(&exe, s))
        .map_err(|e| format!("{}: {e}", exe.display()))
}

/// `silo run --train`: build it counted, run it with `args`, and merge
/// what the run did into the profile `to`, answering the program's status.
/// See `pgo`.
fn train(
    file: &std::path::Path,
    build: &BuildOptions,
    to: &std::path::Path,
    args: &[String],
) -> Result<i32, String> {
    let place = cut::Place::beside(file)?;
    let target = build.target()?;
    if !target.is_host() {
        return Err(format!(
            "a training run runs here, so it builds for this system, not `{}`: \
             build for it with `--profile-generate` and run it there",
            target.triple()
        ));
    }
    let exe = cut::build(file, &place, build.level(), target, &pgo::Pgo::Generate)?;
    if is_library(&exe) {
        return Err(format!(
            "{} is a library, with nothing of its own to run: build it with \
             `--profile-generate`, and run what loads it",
            exe.display()
        ));
    }
    // A directory of its own, emptied first: every process the run starts
    // writes a raw profile, and only this run's are merged.
    let raw = exe.with_extension("profraw.d");
    let _ = std::fs::remove_dir_all(&raw);
    std::fs::create_dir_all(&raw)
        .map_err(|e| format!("could not create {}: {e}", raw.display()))?;
    let raw = std::path::absolute(&raw).unwrap_or(raw);
    let status = std::process::Command::new(&exe)
        .args(args)
        .env("LLVM_PROFILE_FILE", raw.join("%p.profraw"))
        .status()
        .map(|s| status::exit_code(&exe, s))
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    let found = pgo::raw_in(&raw);
    if found.is_empty() {
        return Err(format!(
            "the run wrote no profile: a program writes it when it exits, so one \
             that is killed, or aborts, leaves none (it ended with status {status})"
        ));
    }
    let (clang, _) = aot::clang_for(target)?;
    pgo::merge(&clang, &found, to)?;
    if let Some(of) = pgo::source_of(&exe) {
        let _ = std::fs::write(pgo::source_file(to), format!("{of}\n"));
    }
    let _ = std::fs::remove_dir_all(&raw);
    status::status("Trained", aot::plain_path(&to.display().to_string()));
    Ok(status)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_command_line_is_well_formed() {
        use clap::CommandFactory;
        super::Cli::command().debug_assert();
    }
}
