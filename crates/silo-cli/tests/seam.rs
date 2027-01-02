//! The runtime's C seam (`crates/silo/src/seam/`, `docs/SILO.md`'s "Porting a
//! module to C"), read by a C compiler in every build of the tests -- not only
//! one with the `c-header-core` feature, which compiles it into the runtime.
//!
//! The header's numbers are held to Rust's layout when the runtime builds
//! (`crate::seam`, from what `build.rs` reads out of the header); here its
//! structs are held to the same numbers, by its `_Static_assert`s, and the
//! reference implementation is held to the header's declarations. Together:
//! C's view of a context's head and a heap's core is Rust's.
//!
//! The clang is `SILO_CLANG` or the one on `PATH`, as a build's is. Freestanding,
//! so that nothing but the compiler's own headers is wanted.

use std::path::{Path, PathBuf};
use std::process::Command;

fn seam() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../silo/src/seam")
}

fn clang() -> String {
    std::env::var("SILO_CLANG")
        .ok()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "clang".into())
}

/// `file`, read by clang as C11 with every warning an error, and nothing
/// made.
fn syntax(file: &Path) {
    let out = Command::new(clang())
        .args([
            "-std=c11",
            "-ffreestanding",
            "-fsyntax-only",
            "-Wall",
            "-Wextra",
            "-Werror",
        ])
        .arg("-I")
        .arg(seam())
        .arg(file)
        .output()
        .unwrap_or_else(|e| panic!("could not run {}: {e}", clang()));
    assert!(
        out.status.success(),
        "{} does not compile:\n{}",
        file.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn header_layout_is_what_it_says() {
    syntax(&seam().join("silo_core.h"));
}

#[test]
fn reference_implementation_keeps_to_the_header() {
    syntax(&seam().join("silo_core.c"));
}
