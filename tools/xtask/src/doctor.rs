//! Looks for what the build needs.

use std::path::PathBuf;
use std::process::Command;

/// The oldest Qt that the interface is written for.
const QT: (u32, u32) = (6, 4);

/// The modules that the interface imports, with their directories below `qml`.
const MODULES: &[&str] = &[
    "QtQuick",
    "QtQuick/Controls",
    "QtQuick/Controls/Basic",
    "QtQuick/Layouts",
    "QtQuick/Shapes",
    "QtQuick/Templates",
];

/// The first line that a program prints.
fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    output.status.success().then(|| text.lines().next().unwrap_or_default().trim().to_owned())
}

/// The compiler for C. On Windows, Rust finds the one of Visual Studio by
/// itself, though it is in no PATH.
pub(crate) fn compiler() -> Option<String> {
    if !cfg!(windows) {
        return output("cc", &["--version"]);
    }
    let programs = std::env::var("ProgramFiles(x86)").ok()?;
    let finder = format!(r"{programs}\Microsoft Visual Studio\Installer\vswhere.exe");
    let tools = "Microsoft.VisualStudio.Component.VC.Tools.x86.x64";
    let args = ["-latest", "-products", "*", "-requires", tools, "-property", "installationPath"];
    output(&finder, &args).filter(|path| !path.is_empty())
}

/// The qmake to use, chosen as cxx-qt does.
pub(crate) fn qmake() -> Option<String> {
    let named = std::env::var("QMAKE").ok();
    let mut all = named.into_iter().chain(["qmake6", "qmake-qt6", "qmake"].map(str::to_owned));
    all.find(|qmake| output(qmake, &["-query", "QT_VERSION"]).is_some_and(|version| version.starts_with('6')))
}

/// The version of libvpx, if pkg-config knows it.
pub(crate) fn vpx() -> Option<String> {
    output("pkg-config", &["--modversion", "vpx"])
}

/// What qmake says about its Qt.
pub(crate) fn qmake_query(property: &str) -> Option<String> {
    output(&qmake()?, &["-query", property])
}

/// Where a tool of Qt is.
pub(crate) fn qt_tool(name: &str) -> Option<PathBuf> {
    let qmake = qmake()?;
    ["QT_HOST_BINS", "QT_HOST_LIBEXECS", "QT_INSTALL_BINS"].iter().find_map(|property| {
        let dir = output(&qmake, &["-query", property])?;
        let tool = PathBuf::from(dir).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        tool.is_file().then_some(tool)
    })
}

pub(crate) fn run() -> Result<(), String> {
    let mut missing = 0;
    let mut report = |name: &str, found: Option<String>, hint: &str| {
        if let Some(found) = found {
            println!("  ok       {name}: {found}");
        } else {
            missing += 1;
            println!("  missing  {name}: {hint}");
        }
    };

    println!("For everything:");
    report("Rust", output("rustc", &["--version"]), "see https://rustup.rs");
    // For aws-lc and for the OpenSSL that SQLCipher uses.
    report("C compiler", compiler(), "install the C and C++ compiler of your system");
    report("Perl", output("perl", &["-e", "print $^V"]), "needed to build OpenSSL for the database");
    if !cfg!(windows) {
        // OpenSSL does not understand the make of BSD.
        let make = if cfg!(target_os = "freebsd") { "gmake" } else { "make" };
        report(make, output(make, &["--version"]), "needed to build OpenSSL for the database");
    }

    println!("For the app:");
    let qmake = qmake();
    let version = qmake.as_deref().and_then(|qmake| output(qmake, &["-query", "QT_VERSION"]));
    let good = version.filter(|version| {
        let mut parts = version.split('.').map_while(|part| part.parse().ok());
        (parts.next(), parts.next()) >= (Some(QT.0), Some(QT.1))
    });
    let hint =
        format!("Qt {}.{} or later; QMAKE names its qmake (on Debian: qt6-declarative-dev)", QT.0, QT.1);
    report("Qt", good, &hint);
    // The build looks there first.
    let named = std::env::var("VPX_LIB_DIR").ok();
    let vpx = named.or_else(vpx);
    let hint = "for the pictures of calls (on Debian: libvpx-dev); or VPX_LIB_DIR and VPX_INCLUDE_DIR";
    report("libvpx", vpx, hint);
    if cfg!(target_os = "linux") {
        let udev = output("pkg-config", &["--modversion", "libudev"]);
        report("libudev", udev, "for security keys (on Debian: libudev-dev)");
        let pipewire = output("pkg-config", &["--modversion", "libpipewire-0.3"]);
        report(
            "PipeWire",
            pipewire,
            "to share the screen (on Debian: libpipewire-0.3-dev and libspa-0.2-dev)",
        );
    }
    for tool in ["lrelease", "lupdate"] {
        let path = qt_tool(tool).map(|path| path.display().to_string());
        report(tool, path, "part of Qt Linguist (on Debian: qt6-l10n-tools)");
    }
    let qml = qmake.and_then(|qmake| output(&qmake, &["-query", "QT_INSTALL_QML"])).map(PathBuf::from);
    for module in MODULES {
        let found = qml.as_ref().map(|dir| dir.join(module)).filter(|dir| dir.join("qmldir").is_file());
        let package = format!("qml6-module-{}", module.to_lowercase().replace('/', "-"));
        report(
            module,
            found.map(|dir| dir.display().to_string()),
            &format!("a QML module of Qt (on Debian: {package})"),
        );
    }

    if missing == 0 { Ok(()) } else { Err(format!("Missing: {missing}")) }
}
