# Development

| Command | What it does |
| ------- | ------------ |
| `cargo xtask doctor` | Checks that everything needed is there |
| `cargo xtask run` | Builds and starts the app |
| `cargo xtask check` | Formatting, lints and the compatibility files |
| `cargo xtask test` | The tests that need neither Qt nor a server |
| `cargo xtask test --suite app` | The tests of the app; needs Qt |
| `cargo xtask test --suite ferrixd` | Runs against a real ferrixd 1.18.0, which it builds once. `FERRIXD_BIN` names one you have |
| `cargo xtask smoke` | Starts the app without a screen, to see whether its interface loads |
| `cargo xtask package <kind>` | Makes a [package](../packaging/README.md) |
| `cargo xtask regression <commit>` | Measures that commit and this one (with criterion), and fails if something has become much slower |
| `cargo deny check` | Licenses, sources and known problems of all crates; needs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) |
| `cargo xtask translations` | Takes new texts into the translations |

Plain `cargo build` and `cargo test` leave the app out, so that they work
without Qt.

## Windows, macOS and FreeBSD

CI shows what each of them needs: [ci.yml](../../.github/workflows/ci.yml).
`VPX_LIB_DIR` and `VPX_INCLUDE_DIR` name libvpx where there is no pkg-config, as
on Windows, and `LIBCLANG_PATH` the directory with libclang. Xcode 26
needs Qt 6.10, and on an ARM Mac maybe `CXXFLAGS="-include arm_acle.h"`. FreeBSD
needs `CXXFLAGS=-I/usr/local/include`.

## Rules

- No `unwrap`, `expect` or `panic!` outside tests. Only the bridge to Qt may use
  `unsafe`.
- What changes the behavior has a test. What a server takes part in has one in
  `crates/ferrix-core/tests/ferrixd.rs`.
- A capability changes its state in `docs/compatibility` with the code.
- No message, password or name goes into the log.

## Trying the app

`--data <directory>` keeps everything in a directory of its own:

```sh
cargo xtask run -- --data /tmp/ferrix-try
```

Two with the same directory are one: the second start only brings the window of
the first to the front, or hands it a link.

The colors are in `ui/Theme.qml`; a test checks their contrast. Every text in
the interface goes through `qsTr`. After a change, run `cargo xtask
translations` and complete `i18n/de.ts`; a test fails as long as something is
missing.

How to build it for phones: [phones.md](phones.md).

How fast it is, and how to measure it: [performance.md](performance.md).

## License

The project has no license yet. These points matter for the decision:

- ferrixd is under MIT OR Apache-2.0, and so is the parser that Ferrix uses.
- The Rust dependencies are under permissive licenses, apart from one under
  MPL-2.0 (`cargo tree -p ferrix-app -f "{p} {l}"` lists all). SQLCipher has a
  BSD license and OpenSSL 3 has Apache-2.0; both ask for a notice.
- Qt is under LGPL-3.0 or a commercial license. With the LGPL, Qt has to stay
  replaceable, which is easy with dynamic linking on the desktop. For iOS, and
  for its store, it needs a closer look by somebody who knows the law.
