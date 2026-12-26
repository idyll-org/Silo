//! **Native executables**, compiled by LLVM: the AxCut a program of Cut is
//! lowered to, compiled to LLVM IR by `silo-llvm`, split into units that clang
//! compiles in parallel, and linked with the Silo runtime library into an
//! executable -- or, for a program that exports functions to C, a library of
//! them -- under `target/release/native/silo/` beside the program (or
//! `native/<triple>/silo/`, for a target other than this machine). See
//! `docs/SILO.md`.
//!
//! # The runtime to link
//!
//! `libsilo.a` (`silo.lib` on Windows) built for the target: where
//! `SILO_RUNTIME` names it; else, for this machine, the one built into this
//! `silo` (see `build.rs`); else beside this `silo`, as
//! `lib/<triple>/<library>`, `../lib/<library>` or plain `<library>` for this
//! machine; else, in a checkout, where `cargo build --release -p silo` leaves
//! it.
//!
//! It must be built from the same sources as this `silo`'s code generator: a
//! library from other sources lacks the symbol the emitted code refers to (see
//! `crates/silo/build.rs`), so the program does not link.
//!
//! # The compiler
//!
//! clang: `SILO_CLANG`, or the `clang` on `PATH`; for Android, the NDK's.

use crate::artifacts::{self, Profile};
use crate::pgo::Pgo;
use cut_rt::OptLevel;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A processor native code is compiled for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    Aarch64,
    X86_64,
}

impl Arch {
    /// This machine's, if native code is compiled for it.
    pub fn host() -> Option<Arch> {
        if cfg!(target_arch = "aarch64") {
            Some(Arch::Aarch64)
        } else if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else {
            None
        }
    }
}

/// An object format: what a system's executables and libraries are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Elf,
    MachO,
    Coff,
}

impl Format {
    /// This machine's.
    pub fn host() -> Format {
        if cfg!(windows) {
            Format::Coff
        } else if cfg!(target_vendor = "apple") {
            Format::MachO
        } else {
            Format::Elf
        }
    }

    /// What an executable's name ends in.
    pub fn exe_suffix(self) -> &'static str {
        match self {
            Format::Coff => ".exe",
            _ => "",
        }
    }

    /// What a shared library of `name` is called.
    pub fn library_name(self, name: &str) -> String {
        match self {
            Format::Elf => format!("lib{name}.so"),
            Format::MachO => format!("lib{name}.dylib"),
            Format::Coff => format!("{name}.dll"),
        }
    }
}

/// The runtime library's file name, for `format`.
pub fn library(format: Format) -> &'static str {
    match format {
        Format::Coff => "silo.lib",
        Format::MachO | Format::Elf => "libsilo.a",
    }
}

/// The symbol a runtime library built from the sources this `silo` was
/// defines.
pub fn symbol() -> String {
    silo_llvm::runtime_symbol()
}

/// The system a native build is for. The object format follows from it,
/// but not the other way round: Android's is ELF, as Linux's is, and its C
/// library, loader and linker are not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    Linux,
    Android,
    MacOs,
    Windows,
    /// An iPhone or iPad.
    Ios,
    /// The iOS simulator, on a Mac: iOS's libraries, the Mac's processor.
    IosSim,
}

impl Os {
    /// The system this `silo` runs on.
    pub fn host() -> Os {
        if cfg!(target_os = "android") {
            Os::Android
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }

    pub fn format(self) -> Format {
        match self {
            Os::Linux | Os::Android => Format::Elf,
            Os::MacOs | Os::Ios | Os::IosSim => Format::MachO,
            Os::Windows => Format::Coff,
        }
    }

    /// iOS, on a device or the simulator: no code loaded from outside the
    /// app, so a library is a static one, linked in when the app is.
    pub fn is_ios(self) -> bool {
        matches!(self, Os::Ios | Os::IosSim)
    }
}

/// What to compile for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub arch: Arch,
    pub format: Format,
    pub os: Os,
}

impl Target {
    /// The machine this is running on.
    pub fn host() -> Result<Target, String> {
        let arch = Arch::host().ok_or("native code is for aarch64 and x86-64 only")?;
        Ok(Target {
            arch,
            format: Format::host(),
            os: Os::host(),
        })
    }

    /// A target by name: an architecture alone -- `aarch64` (or `arm64`),
    /// `x86_64` (or `x86-64`) -- for this system, or a Rust target triple
    /// for another: `aarch64-linux-android`, `x86_64-apple-darwin`.
    pub fn named(name: &str) -> Result<Target, String> {
        let arch_named = |a: &str| match a {
            "aarch64" | "arm64" => Some(Arch::Aarch64),
            "x86_64" | "x86-64" | "amd64" => Some(Arch::X86_64),
            _ => None,
        };
        if let Some(arch) = arch_named(name) {
            return Ok(Target {
                arch,
                format: Format::host(),
                os: Os::host(),
            });
        }
        let os = match name.split_once('-').map(|(_, rest)| rest) {
            Some("linux-android") => Os::Android,
            Some("unknown-linux-gnu") => Os::Linux,
            Some("apple-darwin") => Os::MacOs,
            Some("pc-windows-msvc") => Os::Windows,
            Some("apple-ios") => Os::Ios,
            Some("apple-ios-sim") => Os::IosSim,
            _ => None.ok_or_else(|| unknown_target(name))?,
        };
        let arch = name
            .split('-')
            .next()
            .and_then(arch_named)
            .ok_or_else(|| unknown_target(name))?;
        Ok(Target {
            arch,
            format: os.format(),
            os,
        })
    }

    /// Is this the machine this is running on, whichever runtime it links?
    pub fn is_host(self) -> bool {
        Target::host().is_ok_and(|h| (h.arch, h.os) == (self.arch, self.os))
    }

    /// The calling convention Silo's functions are in on this target: see
    /// [`silo_llvm::CallConv`].
    pub fn call_conv(self) -> silo_llvm::CallConv {
        silo_llvm::CallConv::for_arch(match self.arch {
            Arch::Aarch64 => "aarch64",
            Arch::X86_64 => "x86_64",
        })
    }

    /// The Rust target the runtime library for this is built for.
    pub fn triple(self) -> &'static str {
        match (self.arch, self.os) {
            (Arch::Aarch64, Os::Android) => "aarch64-linux-android",
            (Arch::X86_64, Os::Android) => "x86_64-linux-android",
            (Arch::Aarch64, Os::MacOs) => "aarch64-apple-darwin",
            (Arch::X86_64, Os::MacOs) => "x86_64-apple-darwin",
            (Arch::Aarch64, Os::Linux) => "aarch64-unknown-linux-gnu",
            (Arch::X86_64, Os::Linux) => "x86_64-unknown-linux-gnu",
            (Arch::Aarch64, Os::Windows) => "aarch64-pc-windows-msvc",
            (Arch::X86_64, Os::Windows) => "x86_64-pc-windows-msvc",
            (Arch::Aarch64, Os::Ios) => "aarch64-apple-ios",
            (Arch::Aarch64, Os::IosSim) => "aarch64-apple-ios-sim",
            // Rust's name for the simulator on an Intel Mac, which is the
            // only iOS there is on x86-64.
            (Arch::X86_64, Os::Ios | Os::IosSim) => "x86_64-apple-ios",
        }
    }

    /// What a library of `name`'s exports is called here: a static one on
    /// iOS, and the platform's shared one elsewhere.
    pub fn library_name(self, name: &str) -> String {
        if self.os.is_ios() {
            format!("lib{name}.a")
        } else {
            self.format.library_name(name)
        }
    }
}

fn unknown_target(name: &str) -> String {
    format!(
        "no native target `{name}` -- there is `aarch64` and `x86_64` for this system, and \
         the triples `aarch64-linux-android`, `x86_64-linux-android`, \
         `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, \
         `x86_64-apple-darwin`, `aarch64-pc-windows-msvc`, `x86_64-pc-windows-msvc`, \
         `aarch64-apple-ios`, `aarch64-apple-ios-sim` and `x86_64-apple-ios`"
    )
}

/// The Android API level a build for Android is for: `SILO_ANDROID_API`, or
/// 24 -- Android 7, the oldest the release's own Android build runs on.
fn android_api() -> String {
    std::env::var("SILO_ANDROID_API")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "24".to_string())
}

/// The NDK's clang, which knows where Android's headers and libraries are:
/// from `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT`, `ANDROID_NDK_LATEST_HOME`
/// (a GitHub runner's) or `ANDROID_NDK`, whichever is set first.
fn ndk_clang() -> Result<String, String> {
    let ndk = [
        "ANDROID_NDK_HOME",
        "ANDROID_NDK_ROOT",
        "ANDROID_NDK_LATEST_HOME",
        "ANDROID_NDK",
    ]
    .iter()
    .find_map(|v| std::env::var_os(v).filter(|p| !p.is_empty()))
    .ok_or(
        "a build for Android needs its NDK: set ANDROID_NDK_HOME to where it is, \
             or SILO_CLANG to its clang",
    )?;
    let host = if cfg!(windows) {
        "windows-x86_64"
    } else if cfg!(target_os = "macos") {
        // The NDK's macOS tools are universal, under this name.
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let exe = if cfg!(windows) { "clang.exe" } else { "clang" };
    let clang = PathBuf::from(ndk)
        .join("toolchains/llvm/prebuilt")
        .join(host)
        .join("bin")
        .join(exe);
    if !clang.is_file() {
        return Err(format!(
            "the Android NDK has no clang at {}: is ANDROID_NDK_HOME the NDK itself?",
            clang.display()
        ));
    }
    Ok(clang.to_string_lossy().into_owned())
}

/// The oldest iOS a build for iOS runs on: `SILO_IOS_MIN`, or 15.0.
fn ios_min() -> String {
    std::env::var("SILO_IOS_MIN")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "15.0".to_string())
}

/// The iOS SDK Xcode has, for a device or the simulator: what `xcrun`
/// says, which is where the headers and libraries a build links against are.
fn ios_sdk(os: Os) -> Result<String, String> {
    let sdk = if os == Os::IosSim {
        "iphonesimulator"
    } else {
        "iphoneos"
    };
    let out = Command::new("xcrun")
        .args(["--sdk", sdk, "--show-sdk-path"])
        .output()
        .map_err(|e| format!("a build for iOS needs Xcode, on a Mac: could not run xcrun: {e}"))?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || path.is_empty() {
        return Err(format!(
            "Xcode has no {sdk} SDK: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(path)
}

/// The clang a native build for `target` runs, and what it is told of the
/// target: `SILO_CLANG` or the `clang` on `PATH`, given `--target`. A build
/// for Android takes the NDK's, and names the API level in the triple; one
/// for iOS names the oldest iOS it runs on, and the SDK it links against.
pub fn clang_for(target: Target) -> Result<(String, Vec<String>), String> {
    let set = std::env::var("SILO_CLANG").ok().filter(|c| !c.is_empty());
    if target.os == Os::Android {
        let clang = match set {
            Some(c) => c,
            None => ndk_clang()?,
        };
        return Ok((
            clang,
            vec![format!("--target={}{}", target.triple(), android_api())],
        ));
    }
    if target.os.is_ios() {
        // clang's names, not Rust's: `arm64-apple-ios15.0-simulator`.
        let arch = match target.arch {
            Arch::Aarch64 => "arm64",
            Arch::X86_64 => "x86_64",
        };
        let sim = if target.os == Os::IosSim || target.arch == Arch::X86_64 {
            "-simulator"
        } else {
            ""
        };
        let os = if sim.is_empty() { Os::Ios } else { Os::IosSim };
        return Ok((
            set.unwrap_or_else(|| "clang".into()),
            vec![
                format!("--target={arch}-apple-ios{}{sim}", ios_min()),
                "-isysroot".to_string(),
                ios_sdk(os)?,
            ],
        ));
    }
    Ok((
        set.unwrap_or_else(|| "clang".into()),
        vec![format!("--target={}", target.triple())],
    ))
}

/// [`build_native`] of a program that is AxCut already -- what `lowered`
/// answers, asked for only if the executable there is not this one's: a
/// program of Cut, which a front end other than this compiler's wrote.
pub fn build_native_of(
    root: &Path,
    profile: Profile,
    opt: OptLevel,
    name: &str,
    target: Target,
    inputs: Option<u64>,
    pgo: &Pgo,
    lowered: impl FnOnce() -> Result<axcut::Program, String>,
) -> Result<PathBuf, String> {
    let mut dir = native_dir(root, profile, target);
    // A counted build is a program of its own, and never shares an object or
    // an executable with the ordinary one.
    if *pgo == Pgo::Generate {
        dir = dir.join("instrumented");
    }
    let exe = dir.join(format!("{name}{}", target.format.exe_suffix()));
    let runtime = runtimes(target)?
        .into_iter()
        .next()
        .ok_or("no Silo runtime library")?;
    let stamp = exe.with_extension("stamp");
    let meta = std::fs::metadata(&runtime).ok();
    // The runtime library, as how long it is and when it was written.
    let linked_with = meta
        .iter()
        .flat_map(|m| m.len().to_le_bytes())
        .chain(
            meta.iter()
                .filter_map(|m| m.modified().ok())
                .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .flat_map(|d| d.as_nanos().to_le_bytes()),
        )
        .collect::<Vec<u8>>();
    let collector = cycles()?;
    let keyed = inputs.map(|f| {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in f
            .to_le_bytes()
            .into_iter()
            .chain(opt.name().bytes())
            .chain(target.triple().bytes())
            .chain(collector.name().bytes())
            .chain(linked_with.iter().copied())
            .chain(pgo.key())
            // How a program of Cut is lowered, where it is one.
            .chain(
                std::env::var("IDYLL_CUT_INLINE")
                    .unwrap_or_default()
                    .into_bytes(),
            )
            .chain(
                std::env::var("IDYLL_CUT_GENERIC")
                    .unwrap_or_default()
                    .into_bytes(),
            )
        {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("inputs {h:016x}")
    });
    if let Some(want) = &keyed
        && exe.exists()
        && std::fs::read_to_string(&stamp).is_ok_and(|had| had == *want)
    {
        return Ok(exe);
    }
    // Everything from here is the native half of the build, and on a large
    // program the longest part of it: said, so that it is not taken for a
    // hang.
    crate::status::status("Lowering", format!("`{name}` for Silo"));
    let lowered = lowered()?;
    // A program that exports functions to C is a library of them, and is
    // linked as one: no `main`, and named as the platform names a library.
    let library = !lowered.exports.is_empty();
    let exe = if library {
        dir.join(target.library_name(name))
    } else {
        exe
    };
    let stamp = exe.with_extension("stamp");
    let units = silo_llvm::with_cycles(collector, || {
        silo_llvm::compile_split(&lowered, silo_llvm::UNIT, target.call_conv())
    })
    .map_err(|e| e.msg)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    // Which program this is, for a profile of it: the IR clang is given.
    let source = format!(
        "{:016x}",
        crate::pgo::fnv(
            units
                .iter()
                .flat_map(|u| u.text.bytes())
                .chain(opt.name().bytes())
                .chain(target.triple().bytes())
        )
    );
    match pgo {
        Pgo::Generate => {
            let _ = std::fs::write(crate::pgo::source_file(&exe), format!("{source}\n"));
        }
        Pgo::Use(p) => {
            let shown = plain_path(&p.path.display().to_string());
            match crate::pgo::source_of(&p.path) {
                Some(of) if of != source => crate::status::status(
                    "Guided",
                    format!(
                        "by {shown}, a profile of an older build: what has changed since is unguided"
                    ),
                ),
                _ => crate::status::status("Guided", format!("by {shown}")),
            }
        }
        Pgo::Off => {}
    }
    // Unchanged module and runtime: the executable there is this one.
    let want = keyed.unwrap_or_else(|| {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in units
            .iter()
            .flat_map(|u| u.text.bytes())
            .chain(opt.name().bytes())
            .chain(linked_with.iter().copied())
            .chain(pgo.key())
            // How a program of Cut is lowered, where it is one.
            .chain(
                std::env::var("IDYLL_CUT_INLINE")
                    .unwrap_or_default()
                    .into_bytes(),
            )
            .chain(
                std::env::var("IDYLL_CUT_GENERIC")
                    .unwrap_or_default()
                    .into_bytes(),
            )
        {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    });
    if exe.exists() && std::fs::read_to_string(&stamp).is_ok_and(|had| had == want) {
        prune_units(&dir, name, &unit_paths(&dir, name, &units));
        return Ok(exe);
    }
    // A unit whose text is what its object was compiled from is not compiled
    // again: its module has not changed, and neither has anything it names.
    let modules = unit_paths(&dir, name, &units);
    let kept = dir.join(format!("{name}.units"));
    let had = objects_kept(&kept);
    let prints: Vec<String> = units
        .iter()
        .map(|u| unit_print(&u.text, opt, target, pgo))
        .collect();
    let have: Vec<bool> = modules
        .iter()
        .zip(&prints)
        .map(|(m, print)| {
            let object = m.with_extension("o");
            units.len() > 1
                && object.exists()
                && object
                    .file_name()
                    .and_then(|f| f.to_str())
                    .is_some_and(|f| had.get(f) == Some(print))
        })
        .collect();
    // Forgotten until the objects are there: a build that stops half way
    // leaves nothing that says an object is what it is not.
    let _ = std::fs::remove_file(&kept);
    for ((path, u), have) in modules.iter().zip(&units).zip(&have) {
        if !have {
            write(path, u.text.as_bytes())?;
        }
    }
    let reused = have.iter().filter(|h| **h).count();
    if reused > 0 {
        crate::status::status(
            "Reusing",
            format!("{reused} of {} objects of `{name}`", units.len()),
        );
    }
    clang_link(&modules, &have, &runtime, &exe, opt, target, library, pgo)?;
    let _ = std::fs::write(&stamp, &want);
    let listed: String = modules
        .iter()
        .zip(&prints)
        .filter_map(|(m, print)| {
            let object = m.with_extension("o");
            Some(format!("{}\t{print}\n", object.file_name()?.to_str()?))
        })
        .collect();
    let _ = std::fs::write(&kept, listed);
    // The IR was only ever clang's input -- several times the size of the
    // objects it made -- and nothing reads it again: the next build writes it
    // afresh. Kept when the link fails, which is when someone wants to read it,
    // and with `SILO_KEEP_IR`, for someone who wants to read it anyway.
    if std::env::var_os("SILO_KEEP_IR").is_some() {
        return Ok(exe);
    }
    for m in &modules {
        let _ = std::fs::remove_file(m);
    }
    prune_units(&dir, name, &modules);
    Ok(exe)
}

/// What says a unit's object is the one its text compiles to: the text, and
/// how it was compiled.
/// How a Silo program that can tie a knot finds its cycles: what
/// `IDYLL_CYCLES` says -- `tracing`, the default, or `trial` -- which a
/// profile's `cycles` sets when the environment does not. See `docs/SILO.md`,
/// "Cycles".
pub fn cycles() -> Result<silo_llvm::Cycles, String> {
    match std::env::var("IDYLL_CYCLES") {
        Err(_) => Ok(silo_llvm::Cycles::default()),
        Ok(s) => silo_llvm::Cycles::named(s.trim()).ok_or_else(|| {
            format!("IDYLL_CYCLES is `{s}`: `tracing` or `trial`, for how Silo finds cycles")
        }),
    }
}

fn unit_print(text: &str, opt: OptLevel, target: Target, pgo: &Pgo) -> String {
    // Two hashes of the same bytes, differently seeded: 128 bits between an
    // object and being taken for another's.
    let mut a: u64 = 0xcbf2_9ce4_8422_2325;
    let mut b: u64 = 0x8422_2325_cbf2_9ce4;
    for byte in text
        .bytes()
        .chain(opt.name().bytes())
        .chain(target.triple().bytes())
        .chain(pgo.key())
    {
        a ^= u64::from(byte);
        a = a.wrapping_mul(0x0100_0000_01b3);
        b = (b ^ u64::from(byte))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(23);
    }
    format!("{a:016x}{b:016x}")
}

/// The objects the last build left, each with the print of the unit it was
/// compiled from: `<object>\t<print>` a line, in the file at `kept`.
fn objects_kept(kept: &Path) -> std::collections::HashMap<String, String> {
    std::fs::read_to_string(kept)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(object, print)| (object.to_string(), print.to_string()))
        .collect()
}

/// Remove what an earlier build of `name` left in `dir` that the executable
/// there was not linked from: its LLVM IR, and the objects of modules that
/// are not among `modules`, this build's -- `name.o` too, when one module was
/// compiled and linked in a single step.
fn prune_units(dir: &Path, name: &str, modules: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let objects: std::collections::HashSet<PathBuf> = if modules.len() == 1 {
        Default::default()
    } else {
        modules.iter().map(|m| m.with_extension("o")).collect()
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file = entry.file_name();
        let Some(rest) = file.to_str().and_then(|f| f.strip_prefix(name)) else {
            continue;
        };
        // `name.ll`, `name.<unit>.ll`, and the same in `.o`: nothing else of
        // the build's is touched.
        let stale = match rest.rsplit_once('.') {
            Some((unit, "ll")) => unit.is_empty() || unit.starts_with('.'),
            Some((unit, "o")) => {
                (unit.is_empty() || unit.starts_with('.')) && !objects.contains(&path)
            }
            _ => false,
        };
        if stale {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Where the LLVM modules `units` of `name` go in `dir`: the first, which
/// holds the tables and the entry points, is `name.ll`, and each of the
/// others is named for what it holds -- `name.Std.Collections.Vector.ll`.
fn unit_paths(dir: &Path, name: &str, units: &[silo_llvm::Unit]) -> Vec<PathBuf> {
    units
        .iter()
        .map(|u| {
            if u.name.is_empty() {
                dir.join(format!("{name}.ll"))
            } else {
                dir.join(format!("{name}.{}.ll", u.name))
            }
        })
        .collect()
}

/// Compile the LLVM modules at `modules` -- in parallel, when there are
/// several -- and link them with the runtime library `runtime` into `exe`,
/// with clang (or `SILO_CLANG`), 14 or newer. One that `have` says is
/// compiled already is not compiled again: its object is beside where its
/// text would be.
pub fn clang_link(
    modules: &[PathBuf],
    have: &[bool],
    runtime: &Path,
    exe: &Path,
    opt: OptLevel,
    target: Target,
    library: bool,
    pgo: &Pgo,
) -> Result<(), String> {
    let level = match opt {
        OptLevel::O0 => "-O0",
        OptLevel::O1 => "-O1",
        OptLevel::O2 => "-O2",
    };
    let (clang, triple) = clang_for(target)?;
    let run = |cmd: &mut Command, what: &Path| -> Result<(), String> {
        let output = |cmd: &mut Command| {
            cmd.output().map_err(|e| {
                format!(
                    "could not run {clang}: {e} -- the native backend needs clang, or SILO_CLANG"
                )
            })
        };
        let mut out = output(cmd)?;
        // clang 14, which Ubuntu 22.04 and Debian 12 have, reads the IR's
        // `ptr` only when told to, and says so; 17 no longer knows the flag.
        if !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("-opaque-pointers mode")
        {
            out = output(cmd.args(["-mllvm", "-opaque-pointers"]))?;
        }
        if !out.status.success() {
            // MSVC's linker says what went wrong on stdout.
            return Err(format!(
                "clang could not compile {}:\n{}{}",
                what.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    };
    // A library for iOS is static: the objects and the runtime in one
    // archive, for the app to link.
    let archive = library && target.os.is_ios();
    // One module compiles and links in one step; several are compiled apart
    // first, as many at once as there are cores -- and so is one that goes
    // into an archive, which holds objects.
    let inputs: Vec<PathBuf> = if modules.len() == 1 && !archive {
        modules.to_vec()
    } else {
        let objects: Vec<PathBuf> = modules.iter().map(|m| m.with_extension("o")).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
        let bar = std::sync::Mutex::new(crate::status::Building::new(modules.len()));
        let unit = |i: usize| {
            modules[i]
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned())
        };
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        std::thread::scope(|scope| {
            for _ in 0..cores.min(modules.len()) {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= modules.len() {
                            return;
                        }
                        if have.get(i).copied().unwrap_or(false) {
                            bar.lock().unwrap_or_else(|p| p.into_inner()).step();
                            continue;
                        }
                        bar.lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .working_on(&unit(i));
                        let mut cmd = Command::new(&clang);
                        cmd.arg(level)
                            .arg("-c")
                            .arg("-Wno-override-module")
                            .args(&triple)
                            .args(pgo.compile_flags())
                            .arg("-o")
                            .arg(&objects[i])
                            .arg(&modules[i]);
                        if let Err(e) = run(&mut cmd, &modules[i]) {
                            failed
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .get_or_insert(e);
                            return;
                        }
                        let mut bar = bar.lock().unwrap_or_else(|p| p.into_inner());
                        bar.step();
                        bar.working_on(&unit(i));
                    }
                });
            }
        });
        drop(bar);
        if let Some(e) = failed.into_inner().unwrap_or_else(|p| p.into_inner()) {
            return Err(e);
        }
        objects
    };
    crate::status::status(
        "Linking",
        exe.file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
    );
    if archive {
        // Apple's `libtool` merges the runtime's archive in whole, where `ar`
        // would put the archive itself in this one.
        let libtool = std::env::var("SILO_LIBTOOL").unwrap_or_else(|_| "libtool".into());
        let _ = std::fs::remove_file(exe);
        let out = Command::new(&libtool)
            .arg("-static")
            .arg("-o")
            .arg(exe)
            .args(&inputs)
            .arg(runtime)
            .output()
            .map_err(|e| format!("could not run {libtool}: {e} -- an iOS library needs Xcode's"))?;
        if !out.status.success() {
            return Err(format!(
                "{libtool} could not make {}:\n{}{}",
                exe.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        return Ok(());
    }
    let mut cmd = Command::new(&clang);
    cmd.arg(level)
        .arg("-Wno-override-module")
        .args(&triple)
        .args(pgo.link_flags())
        .arg("-o")
        .arg(exe);
    // One module is compiled in this step, so it is guided or counted here.
    if inputs == modules {
        cmd.args(pgo.compile_flags());
    }
    if library {
        cmd.arg("-shared");
    }
    // Several objects are named in a response file rather than on the command
    // line: a large program is hundreds of them, and a Windows command line
    // holds 32K characters.
    let listed = (inputs.len() > 1).then(|| exe.with_extension("rsp"));
    match &listed {
        Some(rsp) => {
            let text: String = inputs
                .iter()
                .map(|p| format!("\"{}\"\n", p.to_string_lossy().replace('\\', "/")))
                .collect();
            std::fs::write(rsp, text)
                .map_err(|e| format!("could not write {}: {e}", rsp.display()))?;
            cmd.arg(format!("@{}", rsp.display()));
        }
        None => {
            cmd.args(&inputs);
        }
    }
    cmd.arg(runtime);
    for lib in native_system_libs(target) {
        cmd.arg(lib);
    }
    let linked = run(&mut cmd, &modules[0]);
    if let Some(rsp) = listed {
        let _ = std::fs::remove_file(rsp);
    }
    linked
}

/// What clang links a program against besides the runtime library.
fn native_system_libs(target: Target) -> &'static [&'static str] {
    // Bionic is its own C library: its threads are in it, and what Rust's
    // runtime needs besides is the loader's, the system log's, and the
    // unwinder the NDK carries -- what Glade's runtime links on Android too.
    if target.os == Os::Android {
        return &["-ldl", "-llog", "-lunwind", "-lm"];
    }
    // The randomness TLS's cryptography asks the system for is the Security
    // framework's on iOS.
    if target.os.is_ios() {
        return &[
            "-liconv",
            "-framework",
            "Security",
            "-framework",
            "CoreFoundation",
        ];
    }
    match target.format {
        Format::Coff => &[
            "-lkernel32",
            "-lntdll",
            "-luserenv",
            "-lws2_32",
            "-ldbghelp",
            "-lbcrypt",
            "-ladvapi32",
        ],
        Format::MachO => &["-liconv"],
        Format::Elf => &["-lpthread", "-ldl", "-lm"],
    }
}

/// Where what is compiled for `target` goes: the host's where `run` looks;
/// another target's beside it, under its triple -- and without `\\?\`, which
/// `cl` takes for the start of a file name.
pub fn native_dir(root: &Path, profile: Profile, target: Target) -> PathBuf {
    let native = artifacts::native_dir(root, profile);
    let mut dir = PathBuf::from(plain_path(&native.to_string_lossy()));
    if !target.is_host() {
        dir = dir.join(target.triple());
    }
    // Beside Glade's, so the two can be run against each other.
    dir = dir.join("silo");
    dir
}

/// The runtime library built into this `silo`, for the machine it runs on:
/// empty if it was built without it (see `build.rs`).
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime"));

/// The embedded library, as a file a linker can be handed: under
/// `~/.idyll/lib/<its fingerprint>/`, written the first time it is wanted.
/// Its fingerprint names the directory, so a `silo` from other sources writes
/// its own beside it rather than over it.
fn embedded(lib: &str) -> Option<PathBuf> {
    if EMBEDDED.is_empty() {
        return None;
    }
    // Before anything is written: every rebuilt `silo` writes a directory
    // here, and a disk they have filled wants the room back first.
    crate::cache::auto();
    let dir = crate::cache::lib_dir()?.join(symbol());
    let path = dir.join(lib);
    if !std::fs::metadata(&path).is_ok_and(|m| m.len() == EMBEDDED.len() as u64) {
        std::fs::create_dir_all(&dir).ok()?;
        // Whole or not at all: another `silo` may be linking against it.
        let partial = dir.join(format!("{lib}.{}", std::process::id()));
        std::fs::write(&partial, EMBEDDED).ok()?;
        if std::fs::rename(&partial, &path).is_err() {
            let _ = std::fs::remove_file(&partial);
        }
    }
    // Used, not merely written, is what keeps it from being pruned.
    crate::cache::used(&dir);
    Some(path).filter(|p| p.is_file())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Where a runtime library for `target` might be, most wanted first -- see the
/// module docs.
pub fn runtimes(target: Target) -> Result<Vec<PathBuf>, String> {
    let lib = library(target.format);
    if let Some(path) = std::env::var_os("SILO_RUNTIME") {
        let path = PathBuf::from(path);
        return if path.is_file() {
            Ok(vec![path])
        } else {
            Err(format!(
                "SILO_RUNTIME names {}, which is not there",
                path.display()
            ))
        };
    }
    let host = target.is_host();
    let mut candidates = Vec::new();
    if host && let Some(path) = embedded(lib) {
        candidates.push(path);
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        candidates.push(dir.join("lib").join(target.triple()).join(lib));
        if host {
            candidates.push(dir.join("../lib").join(lib));
            candidates.push(dir.join(lib));
        }
    }
    // A checkout: the workspace's own target directory.
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    for profile in ["release", "debug"] {
        candidates.push(built.join(target.triple()).join(profile).join(lib));
        if host {
            candidates.push(built.join(profile).join(lib));
        }
    }
    let found: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|p| p.is_file())
        .map(|p| PathBuf::from(plain_path(&p.to_string_lossy())))
        .collect();
    if !found.is_empty() {
        // One built from this `silo`'s sources first: a checkout's debug
        // build, or an older install, can leave one from other sources
        // earlier in the list, which would not link.
        let symbol = symbol();
        let (mine, others): (Vec<PathBuf>, Vec<PathBuf>) = found
            .into_iter()
            .partition(|p| found_in(p, symbol.as_bytes()));
        return Ok(mine.into_iter().chain(others).collect());
    }
    Err(format!(
        "no Silo runtime library for {t} -- build one with `cargo build --release -p silo \
         --target {t}` in a checkout of Silo, or name it with SILO_RUNTIME",
        t = target.triple()
    ))
}

/// `path` without the `\\?\` Windows puts in front of a long path, which
/// clang takes for the start of a file name.
pub fn plain_path(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
}

/// Whether the runtime library at `path` defines `symbol`: whether the
/// archive's symbol table -- its first member, in GNU's, BSD's and
/// Microsoft's archives alike -- names it.
fn found_in(path: &Path, symbol: &[u8]) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 8 + 60];
    if file.read_exact(&mut head).is_err() || &head[..8] != b"!<arch>\n" {
        return false;
    }
    // A member's header: its name, then at 48 its size, ten digits of text.
    let size: usize = match std::str::from_utf8(&head[8 + 48..8 + 58])
        .ok()
        .and_then(|t| t.trim().parse().ok())
    {
        Some(n) => n,
        None => return false,
    };
    let mut table = vec![0u8; size];
    if file.read_exact(&mut table).is_err() {
        return false;
    }
    let Some(&first) = symbol.first() else {
        return false;
    };
    let mut at = 0;
    while let Some(i) = table[at..].iter().position(|&b| b == first) {
        let start = at + i;
        if table[start..].starts_with(symbol) {
            return true;
        }
        at = start + 1;
    }
    false
}
