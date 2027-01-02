//! Developer commands: `cargo xtask <command>`.

mod compat;
mod doctor;
mod package;
mod regression;
mod release;
mod smoke;

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <command>

  doctor                 Checks that everything needed to build is there
  build [--release]      Builds the app
  build --platform <name> [--release]
                         Builds the app for android, or for ios: see
                         docs/development/phones.md
  run [-- <arguments>]   Builds and starts the app
  check                  Formatting, lints and the compatibility files
  test [--suite <name>]  Runs tests: core (default), app, ferrixd or all.
                         ferrixd needs the server: FERRIXD_BIN names it;
                         otherwise it is built once
  smoke [<program>]      Starts the app without a screen, to see whether its
                         interface loads; <program> is one that is built
  package <kind>         Makes a package: deb, rpm, appimage, windows, macos,
                         freebsd, android, ios, or tree <directory>
  package port           Writes the port for FreeBSD, with its list of crates
  regression <commit>    Measures that commit and this one, and fails if
                         something has become much slower
  release <tag>          Says what is new in this version, or what is missing for
                         its release
  translations           Takes new texts from the interface into the
                         translations
";

/// The release that the suite `ferrixd` runs against. The same commit as that
/// of `ferrix-protocol` in Cargo.toml.
const FERRIXD_COMMIT: &str = "08a2c41a223c7106e42c699f0376a476b9c08376";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["doctor"] => doctor::run(),
        ["build", "--platform", name] => package::phone(name, false),
        ["build", "--platform", name, "--release"] => package::phone(name, true),
        ["build", rest @ ..] => cargo(&[&["build", "-p", "ferrix-app"], rest].concat()),
        ["run", rest @ ..] => cargo(&[&["run", "-p", "ferrix-app"], rest].concat()),
        ["check"] => check(),
        ["release", tag] => release::notes(tag).map(|notes| println!("{notes}")),
        ["test"] | ["test", "--suite", "core"] => cargo(&["test"]),
        ["test", "--suite", "app"] => cargo(&[
            "test",
            "-p",
            "ferrix-app",
            "-p",
            "ferrix-audio",
            "-p",
            "ferrix-passkey",
            "-p",
            "ferrix-video",
        ]),
        ["test", "--suite", "ferrixd"] => ferrixd(),
        ["test", "--suite", "all"] => cargo(&["test"])
            .and_then(|()| {
                cargo(&[
                    "test",
                    "-p",
                    "ferrix-app",
                    "-p",
                    "ferrix-audio",
                    "-p",
                    "ferrix-passkey",
                    "-p",
                    "ferrix-video",
                ])
            })
            .and_then(|()| ferrixd()),
        ["smoke"] => cargo(&["build", "--locked", "-p", "ferrix-app"])
            .and_then(|()| smoke::run(&target().join("debug").join(format!("ferrix-app{EXE_SUFFIX}")))),
        ["smoke", program] => smoke::run(Path::new(program)),
        ["package", "tree", dir] => package::tree(Path::new(dir)),
        ["package", "port"] => package::port(),
        ["regression", than] => regression::run(than),
        // Packages are always what goes to others.
        ["package", kind, "--release"] | ["package", kind] => package::make(kind),
        ["translations"] => translations(),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The directory with the workspace.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Where cargo puts what it builds.
fn target() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), |dir| root().join(dir))
}

fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    match command.current_dir(root()).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{name}: {status}")),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn cargo(args: &[&str]) -> Result<(), String> {
    run(Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())).args(args))
}

fn check() -> Result<(), String> {
    cargo(&["fmt", "--all", "--check"])?;
    compat::check()?;
    release::check()?;
    let lints = ["clippy", "--workspace", "--all-targets"];
    // Without Qt, the rest can still be checked.
    if doctor::qmake().is_none() {
        eprintln!("Qt is not there: the app is not checked.");
        return cargo(&["clippy", "--all-targets", "--", "-D", "warnings"]);
    }
    cargo(&[&lints[..], &["--", "-D", "warnings"]].concat())
}

fn ferrixd() -> Result<(), String> {
    let server = match std::env::var_os("FERRIXD_BIN") {
        Some(path) => PathBuf::from(path),
        None => build_ferrixd()?,
    };
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run(Command::new(cargo)
        .args(["test", "-p", "ferrix-core", "--test", "ferrixd", "--", "--ignored"])
        .env("FERRIXD_BIN", server))
}

fn build_ferrixd() -> Result<PathBuf, String> {
    let dir = root().join("target").join(format!("ferrixd-{}", &FERRIXD_COMMIT[..12]));
    let binary = dir.join("bin").join(format!("ferrixd{}", EXE_SUFFIX));
    if !binary.exists() {
        let dir = dir.to_string_lossy();
        let url = "https://github.com/ferrixd/ferrixd";
        cargo(&["install", "--locked", "--git", url, "--rev", FERRIXD_COMMIT, "--root", &dir, "ferrixd"])?;
    }
    binary.canonicalize().map_err(|error| format!("{}: {error}", binary.display()))
}

fn translations() -> Result<(), String> {
    let lupdate = doctor::qt_tool("lupdate").ok_or("lupdate was not found; see `cargo xtask doctor`")?;
    let ui = root().join("crates/ferrix-app/ui");
    let options = ["-no-obsolete", "-locations", "none", "-source-language", "en", "-target-language", "de"];
    run(Command::new(lupdate).args(options).arg(ui).arg("-ts").arg("crates/ferrix-app/i18n/de.ts"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_and_its_parser_are_of_the_same_commit() {
        let manifest = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
        assert!(manifest.contains(&format!("rev = \"{FERRIXD_COMMIT}\"")));
        let facts = std::fs::read_to_string(root().join("docs/compatibility/ferrixd-1.18.0.toml")).unwrap();
        assert!(facts.contains(FERRIXD_COMMIT));
    }

    #[test]
    fn everything_is_translated() {
        let text = std::fs::read_to_string(root().join("crates/ferrix-app/i18n/de.ts")).unwrap();
        assert!(!text.contains("type=\"unfinished\""), "de.ts has texts without a translation");
    }
}
