# Silo

Idyll's release runtime. `idyll run --release`, `idyll build --release` and
`idyll test --release` run programs on it; without `--release` they run on
[Glade](https://github.com/idyll-org/Glade), the bytecode VM.

Idyll's compiler lowers a program to **Cut**, a sequent-calculus IR
([`docs/CUT.md`](https://github.com/idyll-org/Glade/blob/main/docs/CUT.md) in
Glade's repository), and hands it to a runtime as text. `silo` lowers it to
AxCut with the back end Glade and Silo share, compiles that to LLVM IR with
the AxCut paper's reference counting, has clang compile the IR, and links it
with the Silo runtime into an ordinary executable. There is no bytecode in
it and no interpreter: the program runs on the native stack, and every name is
used exactly once, so its memory is counted exactly. Only a program that can
tie a cycle has a collector, for the cycles counting cannot free.
[`docs/SILO.md`](docs/SILO.md) is the design.

```sh
silo run program.cut -- some arguments       # build it, and run it
silo build program.cut                       # under target/release/native/silo/
silo build --target aarch64-linux-android program.cut
silo emit llvm program.cut                   # what clang is given
silo run --train p.profdata program.cut      # run it counted, keep a profile
silo build --profile-use p.profdata program.cut   # a build guided by it
```

The build says what it is doing on standard error, in lines that start with
a right-aligned verb (`   Lowering`, `    Linking`); then the program's output
and exit status are its own.

## Installing

Idyll's install script installs `silo` beside `idyll`, from this repository's
releases: `edge` is `main` as of its last push, `nightly` is `main` once a
day, and a version's tag is a stable release. `silo` needs clang 14 or newer
to build with (`SILO_CLANG` names another; for Android, the NDK's).

`silo` carries the runtime library for the system it runs on. Building for
another takes that system's: `cargo build --release -p silo --target
aarch64-linux-android` in a checkout makes it, and `SILO_RUNTIME` names it. A
build for Android also needs the NDK (`ANDROID_NDK_HOME`), and one for iOS a
Mac with Xcode. What is built for another system is not run.

Every release lists the SHA-256 of its archives in `SHA256SUMS`, which the
install script and idyllup check a download against, and each archive has a
build provenance attestation (`gh attestation verify FILE --repo
idyll-org/Silo`).

To build it yourself:

```sh
cargo build --release -p silo-cli     # target/release/silo
```

A release build builds the runtime library (`libsilo.a`, `silo.lib` on
Windows) into the binary; a debug build finds the one `cargo build --release
-p silo` leaves in `target/`, or the one `SILO_RUNTIME` names.

## The crates

| crate       | holds                                                         |
| ----------- | ------------------------------------------------------------- |
| `silo-llvm` | AxCut to LLVM IR, linearised and counted                      |
| `silo`      | the runtime a program links: blocks, primitives, threads, handlers' stack segments, the cycle collector |
| `silo-cli`  | the `silo` executable                                         |

The back end before them -- Cut read and lowered to AxCut (`cut`, `axcut`),
and what the runtimes agree on (`cut-rt`) -- is Glade's repository's, at the
commit `Cargo.toml` names.

## Testing

```sh
cargo build --release -p silo --lib   # the runtime library the tests link
cargo test --workspace
```

`tests/corpus` is Idyll's Cut corpus: every program of Idyll's test corpora
and tutorial, with what Idyll's reference interpreter says running it gives.
`crates/silo-cli/tests/corpus.rs` builds each with `silo` and holds what it
does to that. `scripts/corpus.sh` copies a newer one from Idyll.
`crates/silo-cli/tests/pgo.rs` trains a program and builds it with its profile.

## AI disclosure

Silo is written with AI coding agents: Anthropic's Claude, through Claude
Code.

## License

BSD 3-Clause; see [LICENSE](LICENSE).
