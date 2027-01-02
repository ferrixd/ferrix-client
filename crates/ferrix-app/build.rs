//! Builds the types for QML, and puts the interface into the program.

// A build script has no better way to say what is wrong than to stop.
#![allow(clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    #[cfg(windows)]
    describe();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    // The QML files are plain resources and not part of the module: cxx-qt 0.10
    // would compile them against the types of the build before.
    CxxQtBuilder::new_qml_module(QmlModule::new("chat.ferrix.core"))
        .qt_module("Network")
        .qt_module("Quick")
        .qt_module("QuickControls2")
        .include_dir("cpp")
        .cpp_file("cpp/engine.cpp")
        .cpp_file("cpp/desktop.h")
        .cpp_file("cpp/desktop.cpp")
        .cpp_file("cpp/pictures.h")
        .cpp_file("cpp/pictures.cpp")
        .file("src/bridge.rs")
        .qrc(interface(&out))
        .qrc(translations(&out))
        .build();
    println!("cargo::rerun-if-changed=cpp");
    // The qrc files are read anew only when one of their files has changed.
    println!("cargo::rerun-if-changed=ui");
    println!("cargo::rerun-if-changed=i18n");
}

/// The icon and the version that Windows shows for the program.
#[cfg(windows)]
fn describe() {
    println!("cargo::rerun-if-changed=../../packaging/windows/ferrix.ico");
    winresource::WindowsResource::new()
        .set_icon("../../packaging/windows/ferrix.ico")
        .set("ProductName", "Ferrix")
        .set("FileDescription", "Ferrix")
        .compile()
        .expect("the resource compiler of Windows works");
}

/// The list of the files in `ui`, with a compression that every Qt can undo: that
/// for Android does not know zstd, which the tool on this computer prefers.
fn interface(out: &Path) -> PathBuf {
    let dir = fs::canonicalize("ui").expect("the directory ui is there");
    let list = fs::read_to_string("ui/ui.qrc").expect("ui.qrc can be read");
    let mut all = String::new();
    for line in list.lines() {
        let name = line.trim().strip_prefix("<file>").and_then(|rest| rest.strip_suffix("</file>"));
        match name {
            Some(name) => {
                let path = dir.join(name).display().to_string();
                // The name of a long path on Windows, which the tool does not know.
                let path = path.trim_start_matches(r"\\?\").replace('\\', "/");
                all += &format!("<file alias=\"{name}\" compression-algorithm=\"zlib\">{path}</file>\n");
            }
            None => all += line,
        }
    }
    let qrc = out.join("ui.qrc");
    fs::write(&qrc, all).expect("the output directory can be written to");
    qrc
}

/// Compiles the translations, and lists them in a resource file.
fn translations(out: &Path) -> PathBuf {
    let lrelease = qt_tool("lrelease");
    let mut files = String::new();
    for entry in fs::read_dir("i18n").expect("the directory i18n is there").flatten() {
        let source = entry.path();
        if source.extension().is_none_or(|extension| extension != "ts") {
            continue;
        }
        let name = source.with_extension("qm").file_name().unwrap_or_default().to_string_lossy().into_owned();
        let status = Command::new(&lrelease)
            .arg("-silent")
            .arg(&source)
            .arg("-qm")
            .arg(out.join(&name))
            .status()
            .unwrap_or_else(|error| panic!("{}: {error}", lrelease.display()));
        assert!(status.success(), "{} is not a valid translation", source.display());
        files += &format!("<file compression-algorithm=\"zlib\">{name}</file>");
    }
    let qrc = out.join("translations.qrc");
    let text = format!("<RCC><qresource prefix=\"/ferrix/i18n\">{files}</qresource></RCC>");
    fs::write(&qrc, text).expect("the output directory can be written to");
    qrc
}

/// Where a tool of Qt Linguist is, according to the same qmake that cxx-qt uses.
fn qt_tool(name: &str) -> PathBuf {
    println!("cargo::rerun-if-env-changed=QMAKE");
    let named = env::var("QMAKE").ok();
    let qmakes = named.iter().map(String::as_str).chain(["qmake6", "qmake-qt6", "qmake"]);
    for qmake in qmakes {
        for property in ["QT_HOST_BINS", "QT_HOST_LIBEXECS", "QT_INSTALL_BINS"] {
            let Ok(output) = Command::new(qmake).args(["-query", property]).output() else { continue };
            let dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
            let tool = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            if tool.is_file() {
                return tool;
            }
        }
    }
    panic!("{name} was not found. It is part of Qt Linguist (on Debian: qt6-l10n-tools)");
}
