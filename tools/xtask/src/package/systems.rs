//! What each system makes of the files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{VERSION, build, copy, create, files, licenses, output, read, run, usual, write};
use crate::doctor;

const MAINTAINER: &str = "ferrixd contributors <noreply@github.com>";
const ABOUT: &str = "A native IRC client, made for ferrixd and useful with any other server.";

fn qt_tool(name: &str) -> Result<PathBuf, String> {
    doctor::qt_tool(name).ok_or_else(|| format!("{name} was not found; it is a part of Qt"))
}

fn ui() -> PathBuf {
    crate::root().join("crates/ferrix-app/ui")
}

pub(super) fn deb(work: &Path, out: &Path) -> Result<String, String> {
    let root = work.join("root");
    usual(&root, "usr", false)?;
    let mit = read(&crate::root().join("LICENSE-MIT"))?;
    write(
        &root.join("usr/share/doc/ferrix/copyright"),
        format!(
            "Ferrix: https://github.com/ferrixd/ferrix-client\n\n\
             Under the MIT license, or the Apache License 2.0, whichever you prefer.\n\
             The latter is in /usr/share/common-licenses/Apache-2.0.\n\
             What is inside from others is in THIRD-PARTY.txt next to this file.\n\n{mit}"
        ),
    )?;
    let arch = output(Command::new("dpkg").arg("--print-architecture"))?.trim().to_owned();
    // It wants to see a source package.
    write(&work.join("debian/control"), "Source: ferrix\n\nPackage: ferrix\nArchitecture: any\n")?;
    let found =
        output(Command::new("dpkg-shlibdeps").args(["-O", "-e", "root/usr/bin/ferrix"]).current_dir(work))?;
    let libraries = found.trim().strip_prefix("shlibs:Depends=").ok_or("dpkg-shlibdeps said nothing")?;
    // The parts of Qt that only the interface names.
    let modules = [
        "qtqml-workerscript",
        "qtquick",
        "qtquick-controls",
        "qtquick-dialogs",
        "qtquick-layouts",
        "qtquick-shapes",
        "qtquick-templates",
        "qtquick-window",
        "qt-labs-folderlistmodel",
    ];
    let modules = modules.map(|module| format!("qml6-module-{module}")).join(", ");
    let size: u64 =
        files(&root)?.iter().filter_map(|file| fs::metadata(file).ok()).map(|file| file.len()).sum();
    let control = format!(
        "Package: ferrix\nVersion: {VERSION}\nArchitecture: {arch}\nMaintainer: {MAINTAINER}\n\
         Installed-Size: {}\nDepends: {libraries}, {modules}, qt6-wayland\n\
         Recommends: qml6-module-qt-labs-platform, qml6-module-qtmultimedia, fonts-noto-color-emoji\n\
         Section: net\nPriority: optional\nHomepage: https://github.com/ferrixd/ferrix-client\n\
         Description: Chat on IRC\n {ABOUT}\n",
        size / 1024
    );
    write(&root.join("DEBIAN/control"), control)?;
    let file = format!("ferrix_{VERSION}_{arch}.deb");
    run(Command::new("dpkg-deb").args(["--root-owner-group", "--build"]).arg(&root).arg(out.join(&file)))?;
    Ok(file)
}

pub(super) fn rpm(work: &Path, out: &Path) -> Result<String, String> {
    let root = work.join("root");
    usual(&root, "usr", false)?;
    let define = |name: &str, value: &str| ["--define".to_owned(), format!("{name} {value}")];
    run(Command::new("rpmbuild")
        .arg("-bb")
        .args(define("ferrix_version", VERSION))
        .args(define("tree", &root.to_string_lossy()))
        .args(define("_topdir", &work.join("rpm").to_string_lossy()))
        .arg(crate::root().join("packaging/linux/ferrix.spec")))?;
    let made = files(&work.join("rpm/RPMS"))?.pop().ok_or("rpmbuild made nothing")?;
    let file = made.file_name().unwrap_or_default().to_string_lossy().into_owned();
    copy(&made, &out.join(&file))?;
    Ok(file)
}

/// `LINUXDEPLOY` names the program that collects the libraries. Its plugin for
/// Qt is next to it.
pub(super) fn appimage(work: &Path, out: &Path) -> Result<String, String> {
    let linuxdeploy = std::env::var("LINUXDEPLOY").map_err(|_| "LINUXDEPLOY names no linuxdeploy")?;
    let root = work.join("AppDir");
    usual(&root, "usr", true)?;
    let file = format!("ferrix-{VERSION}-linux-{}.AppImage", std::env::consts::ARCH);
    let from = |property: &str| doctor::qmake_query(property).map(PathBuf::from).ok_or("Qt was not found");
    let (plugins, qml, libraries) =
        (from("QT_INSTALL_PLUGINS")?, from("QT_INSTALL_QML")?, from("QT_INSTALL_LIBS")?);
    let mut command = Command::new(linuxdeploy);
    command.arg("--appdir").arg(&root);
    // What no import in our own files leads to: playing videos, Wayland
    // without Xwayland, and the dialog for files where the desktop has none.
    let to = root.join("usr/plugins");
    let player = "multimedia/libffmpegmediaplugin.so";
    if plugins.join(player).is_file() {
        copy(&plugins.join(player), &to.join(player))?;
    }
    let wayland =
        ["wayland-shell-integration", "wayland-graphics-integration-client", "wayland-decoration-client"];
    let more = wayland
        .iter()
        .map(|dir| (plugins.join(dir), to.join(dir)))
        .chain([(qml.join("Qt/labs/folderlistmodel"), root.join("usr/qml/Qt/labs/folderlistmodel"))]);
    for (from, to) in more.filter(|(from, _)| from.is_dir()) {
        for file in files(&from)? {
            copy(&file, &to.join(file.strip_prefix(&from).unwrap_or(&file)))?;
        }
    }
    for library in files(&root)?.iter().filter(|file| file.extension().is_some_and(|end| end == "so")) {
        command.arg("--deploy-deps-only").arg(library);
    }
    // (The one without a screen is for trying the package.)
    let platforms = ["libqoffscreen.so", "libqwayland.so", "libqwayland-generic.so", "libqwayland-egl.so"];
    let platforms: Vec<&str> =
        platforms.into_iter().filter(|name| plugins.join("platforms").join(name).is_file()).collect();
    if !platforms.iter().any(|name| name.contains("wayland")) {
        return Err("This Qt has no plugin for Wayland".into());
    }
    command
        .args(["--plugin", "qt", "--output", "appimage"])
        .env("QMAKE", doctor::qmake().ok_or("Qt was not found")?)
        .env("QML_SOURCES_PATHS", ui())
        .env("EXTRA_PLATFORM_PLUGINS", platforms.join(";"))
        .env("LD_LIBRARY_PATH", libraries)
        .env("LDAI_OUTPUT", out.join(&file))
        // The program is stripped, and its tool is older than some libraries.
        .env("NO_STRIP", "1")
        .env("APPIMAGE_EXTRACT_AND_RUN", "1");
    run(command.current_dir(work))?;
    Ok(file)
}

/// One archive that runs from any directory, and an installer if Inno Setup is
/// there.
pub(super) fn windows(work: &Path, out: &Path) -> Result<String, String> {
    let tree = work.join("Ferrix");
    let program = tree.join("ferrix.exe");
    copy(&build()?, &program)?;
    run(Command::new(qt_tool("windeployqt")?)
        .args(["--release", "--no-compiler-runtime", "--no-opengl-sw", "--translations", "de,en", "--qmldir"])
        .arg(ui())
        .arg(&program))?;
    for library in runtime()? {
        copy(&library, &tree.join(library.file_name().unwrap_or_default()))?;
    }
    licenses::put(&tree.join("licenses"), true, None)?;
    let name = format!("ferrix-{VERSION}-windows-{}", std::env::consts::ARCH);
    let file = format!("{name}.zip");
    // The tar of Windows, and not that of Git.
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    run(Command::new(format!(r"{system}\System32\tar.exe"))
        .args(["-a", "-c", "-f"])
        .arg(out.join(&file))
        .arg("-C")
        .arg(work)
        .arg("Ferrix"))?;
    let programs = std::env::var("ProgramFiles(x86)").unwrap_or_default();
    let inno = PathBuf::from(format!(r"{programs}\Inno Setup 6\ISCC.exe"));
    if inno.is_file() {
        run(Command::new(inno)
            .arg(format!("/DVersion={VERSION}"))
            .arg(format!("/DTree={}", tree.display()))
            .arg(format!("/DOut={}", out.display()))
            .arg(crate::root().join("packaging/windows/ferrix.iss")))?;
    } else {
        eprintln!("Inno Setup 6 is not there: no installer.");
    }
    if Command::new("wix").arg("--version").output().is_ok() {
        let source = crate::root().join("packaging/windows");
        run(Command::new("wix")
            .args(["build", "-arch", "x64", "-pdbtype", "none", "-d"])
            .arg(format!("Version={VERSION}"))
            .arg("-d")
            .arg(format!("Tree={}", tree.display()))
            .arg("-b")
            .arg(&source)
            .arg("-o")
            .arg(out.join(format!("{name}.msi")))
            .arg(source.join("ferrix.wxs")))?;
    } else {
        eprintln!("WiX 5 is not there: no MSI.");
    }
    Ok(file)
}

/// The libraries of Visual C++ that every program needs.
fn runtime() -> Result<Vec<PathBuf>, String> {
    let studio = doctor::compiler().ok_or("Visual Studio was not found")?;
    let all = files(&Path::new(&studio).join(r"VC\Redist\MSVC"))?;
    let found: Vec<PathBuf> = all
        .into_iter()
        .filter(|file| {
            let text = file.to_string_lossy();
            text.contains(r"\x64\Microsoft.VC")
                && text.contains(".CRT")
                && !text.contains("onecore")
                && !text.contains("debug_nonredist")
                && text.ends_with(".dll")
        })
        .collect();
    if found.is_empty() { Err("the libraries of Visual C++ were not found".into()) } else { Ok(found) }
}

pub(super) fn macos(work: &Path, out: &Path) -> Result<String, String> {
    let source = crate::root().join("packaging/macos");
    let app = work.join("image/Ferrix.app");
    let contents = app.join("Contents");
    copy(&build()?, &contents.join("MacOS/ferrix"))?;
    copy(&source.join("ferrix.icns"), &contents.join("Resources/ferrix.icns"))?;
    write(&contents.join("Info.plist"), read(&source.join("Info.plist"))?.replace("@version@", VERSION))?;
    licenses::put(&contents.join("Resources/licenses"), true, None)?;
    run(Command::new(qt_tool("macdeployqt")?).arg(&app).arg(format!("-qmldir={}", ui().display())))?;
    // Without a certificate of Apple. An app without any does not start on
    // their own processors, and the one of the linker is for another content.
    run(Command::new("codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app))?;
    run(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(&app))?;
    let image = work.join("image");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", image.join("Applications"))
        .map_err(|error| super::at(&image, &error))?;
    let file = format!("ferrix-{VERSION}-macos-{}.dmg", std::env::consts::ARCH);
    run(Command::new("hdiutil")
        .args(["create", "-volname", "Ferrix", "-format", "UDZO", "-ov", "-srcfolder"])
        .arg(&image)
        .arg(out.join(&file)))?;
    Ok(file)
}

pub(super) fn freebsd(work: &Path, out: &Path) -> Result<String, String> {
    let root = work.join("root");
    usual(&root, "usr/local", false)?;
    let needed = [
        "qt6-base",
        "qt6-declarative",
        "qt6-multimedia",
        "qt6-wayland",
        "libvpx",
        "hidapi",
        "dbus",
        "alsa-lib",
        "pulseaudio",
    ];
    let needed = needed
        .map(|name| output(Command::new("pkg").args(["query", "%n: {origin: %o, version: \"%v\"}", name])));
    let needed = needed.into_iter().collect::<Result<Vec<_>, _>>()?.join("");
    let manifest = format!(
        "name: ferrix\nversion: \"{VERSION}\"\norigin: net-im/ferrix\ncomment: Chat on IRC\n\
         desc: {ABOUT}\nmaintainer: noreply@github.com\nwww: https://github.com/ferrixd/ferrix-client\n\
         prefix: /usr/local\ndeps: {{\n{needed}}}\n"
    );
    write(&work.join("+MANIFEST"), manifest)?;
    let list: Vec<String> = files(&root)?
        .iter()
        .filter_map(|file| Some(format!("/{}\n", file.strip_prefix(&root).ok()?.display())))
        .collect();
    write(&work.join("plist"), list.concat())?;
    create(&work.join("made"))?;
    run(Command::new("pkg")
        .args(["create", "-M"])
        .arg(work.join("+MANIFEST"))
        .arg("-r")
        .arg(&root)
        .arg("-p")
        .arg(work.join("plist"))
        .arg("-o")
        .arg(work.join("made")))?;
    let made = files(&work.join("made"))?.pop().ok_or("pkg made nothing")?;
    let file = format!("ferrix-{VERSION}-freebsd-{}.pkg", std::env::consts::ARCH);
    copy(&made, &out.join(&file))?;
    Ok(file)
}
