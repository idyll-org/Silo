//! The fingerprint of the sources that decide the ABI between the code this
//! crate emits and the runtime it links against, as `SILO_FINGERPRINT`: this
//! crate's, the runtime's, and `cut-rt`'s, where the primitives' codes the
//! emitted calls name are numbered. The runtime exports a symbol named after
//! it (`crates/silo/build.rs` hashes the same trees with the same function,
//! `crates/silo/fingerprint.rs`), and the emitted module refers to that
//! symbol, so a program links only with a runtime built from the same sources.

use std::path::{Path, PathBuf};

include!("../silo/fingerprint.rs");

fn main() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    // `cut-rt` says where it is: see its `build.rs`, in Glade's repository.
    let rt = PathBuf::from(std::env::var("DEP_CUT_RT_ROOT").expect("cut-rt says where it is"));
    let roots = [here.join("src"), here.join("../silo/src"), rt.join("src")];
    println!("cargo:rustc-env=SILO_FINGERPRINT={}", fingerprint(&roots));
}
