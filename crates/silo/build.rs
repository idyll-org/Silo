//! The fingerprint of the sources that decide the ABI between the code
//! `silo-llvm` emits and this runtime, as `SILO_FINGERPRINT`: that crate's,
//! this one's, and `cut-rt`'s, where the primitives' codes the emitted calls
//! name are numbered. The library exports a symbol named after it, and the
//! emitted module refers to that symbol, so a program links only with a
//! runtime built from the sources its compiler was.
//!
//! `crates/silo-llvm/build.rs` hashes the same trees with the same function,
//! `fingerprint.rs`.

use std::path::{Path, PathBuf};

include!("fingerprint.rs");

fn main() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    // `cut-rt` says where it is: see its `build.rs`, in Glade's repository.
    let rt = PathBuf::from(std::env::var("DEP_CUT_RT_ROOT").expect("cut-rt says where it is"));
    let roots = [
        here.join("../silo-llvm/src"),
        here.join("src"),
        rt.join("src"),
    ];
    println!("cargo:rustc-env=SILO_FINGERPRINT={}", fingerprint(&roots));
}
