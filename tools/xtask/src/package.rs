//! Makes packages to install. Each kind is made on the system that it is for.

mod licenses;
mod phones;
mod systems;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{cargo, run, target};

pub(crate) const KINDS: &str =
    "deb, rpm, appimage, windows, macos, freebsd, android, ios, or tree <directory>";

/// How the program is called on all desktops and in all stores.
const ID: &str = "chat.ferrix.Ferrix";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// An app for a phone. Without `release`, one for trying things out.
pub(crate) fn phone(name: &str, release: bool) -> Result<(), String> {
    let out = absolute(&target().join("packages"))?;
    create(&out)?;
    let work = absolute(&target().join("mobile").join(name))?;
    let all = match name {
        "android" => phones::android(&work, &out, release),
        "ios" => phones::ios(&work, &out, release).map(|file| vec![file]),
        _ => return Err(format!("There is no platform {name}, only: android, ios")),
    }?;
    for file in all {
        println!("{}", out.join(file).display());
    }
    Ok(())
}

pub(crate) fn make(kind: &str) -> Result<(), String> {
    let out = target().join("packages");
    create(&out)?;
    let work = target().join("package").join(kind);
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|error| at(&work, &error))?;
    }
    create(&work)?;
    // The tools run in other directories.
    let (work, out) = (absolute(&work)?, absolute(&out)?);
    let one = |file: String| vec![file];
    let all = match kind {
        "deb" => systems::deb(&work, &out).map(one),
        "rpm" => systems::rpm(&work, &out).map(one),
        "appimage" => systems::appimage(&work, &out).map(one),
        "windows" => systems::windows(&work, &out).map(one),
        "macos" => systems::macos(&work, &out).map(one),
        "freebsd" => systems::freebsd(&work, &out).map(one),
        "android" => phones::android(&work, &out, true),
        "ios" => phones::ios(&work, &out, true).map(one),
        _ => return Err(format!("There is no package {kind}, only: {KINDS}")),
    }?;
    let crates = match kind {
        "android" => licenses::crates(Some("aarch64-linux-android")),
        "ios" => licenses::crates(Some("aarch64-apple-ios")),
        _ => licenses::crates(None),
    }?;
    for file in all {
        let bill = out.join(format!("{}.cdx.json", file.trim_end_matches(".tar")));
        write(&bill, licenses::bill(&crates)?)?;
        println!("{}", out.join(file).display());
    }
    Ok(())
}

/// Writes the port for FreeBSD. Nothing is built for it.
pub(crate) fn port() -> Result<(), String> {
    let source = crate::root().join("packaging/freebsd");
    let port = target().join("packages/port/net-im/ferrix");
    write(&port.join("Makefile"), read(&source.join("Makefile"))?.replace("@version@", VERSION))?;
    copy(&source.join("pkg-descr"), &port.join("pkg-descr"))?;
    write(&port.join("Makefile.crates"), licenses::port(&read(&crate::root().join("Cargo.lock"))?)?)?;
    println!("{}", port.display());
    Ok(())
}

/// Builds the app and puts it where systems with `/usr` want it.
pub(crate) fn tree(root: &Path) -> Result<(), String> {
    usual(root, "usr", false)
}

/// The same below another prefix. With `all`, libraries of others are in the
/// package, and their licenses have to be as well.
fn usual(root: &Path, prefix: &str, all: bool) -> Result<(), String> {
    let source = crate::root().join("packaging");
    let linux = source.join("linux");
    let prefix = root.join(prefix);
    let share = prefix.join("share");
    copy(&build()?, &prefix.join("bin/ferrix"))?;
    copy(&linux.join(format!("{ID}.desktop")), &share.join(format!("applications/{ID}.desktop")))?;
    copy(&linux.join(format!("{ID}.metainfo.xml")), &share.join(format!("metainfo/{ID}.metainfo.xml")))?;
    let icons = share.join("icons/hicolor");
    copy(&source.join("icon.svg"), &icons.join(format!("scalable/apps/{ID}.svg")))?;
    copy(&linux.join("icon.png"), &icons.join(format!("256x256/apps/{ID}.png")))?;
    licenses::put(&share.join("doc/ferrix"), all, None)
}

/// The app as it goes to others.
fn build() -> Result<PathBuf, String> {
    // The names of functions are of use to nobody who installs it.
    let strip = ["--config", "profile.release.strip=true", "--config", "profile.release.debug=0"];
    cargo(&[&["build", "--locked", "--release", "-p", "ferrix-app"], &strip[..]].concat())?;
    Ok(target().join("release").join(format!("ferrix-app{}", std::env::consts::EXE_SUFFIX)))
}

// --- files ---

fn at(path: &Path, error: &dyn std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    // `canonicalize` gives names on Windows that many tools do not know.
    std::path::absolute(path).map_err(|error| at(path, &error))
}

fn create(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|error| at(dir, &error))
}

fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    path.parent().map_or(Ok(()), create)?;
    fs::write(path, text).map_err(|error| at(path, &error))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| at(path, &error))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    to.parent().map_or(Ok(()), create)?;
    fs::copy(from, to).map(|_| ()).map_err(|error| at(from, &error))
}

/// All files below a directory.
fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).map_err(|error| at(dir, &error))?.flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() { all.extend(files(&path)?) } else { all.push(path) }
    }
    all.sort();
    Ok(all)
}

/// What a program prints.
fn output(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|error| format!("{name}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{name}: {}\n{}", output.status, String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8(output.stdout).map_err(|error| format!("{name}: {error}"))
}
