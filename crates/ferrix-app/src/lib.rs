//! The app of Ferrix.
//!
//! The engine of `ferrix-core` does the work; [`presenter`] turns what it says
//! into rows and JSON values; [`bridge`] hands those to QML, in `ui/`.

mod autostart;
mod bridge;
mod clock;
mod code;
mod emoji;
mod files;
mod held;
mod link;
mod markdown;
mod motion;
mod notify;
mod presenter;
mod request;
mod rows;
mod studio;
mod system;

use std::path::PathBuf;
use std::process::ExitCode;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QQuickStyle, QString, QUrl};

use presenter::Paths;

const HELP: &str = "\
Ferrix, a client for IRC

Usage: ferrix-app [options] [irc://<server>/<channel>]

  --data <directory>  Keep everything in this directory, apart from the usual
                      place. Good for trying something out
  --hidden            Start in the background, if the system shows an icon for it
  -h, --help          Show this text
  -V, --version       Show the version

FERRIX_LOG=debug shows what happens inside, without passwords or messages.
";

/// Runs the app with the arguments of this program.
pub fn main() -> ExitCode {
    // Otherwise the linker leaves out what nothing names: the types for QML,
    // and the interface itself.
    cxx_qt::init_crate!(cxx_qt);
    cxx_qt::init_crate!(cxx_qt_lib);
    cxx_qt::init_crate!(ferrix_app);
    cxx_qt::init_qml_module!("chat.ferrix.core");
    let mut args = std::env::args().skip(1);
    let mut data = None;
    let mut hidden = false;
    let mut link = String::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--hidden" => hidden = true,
            text if link::read(text).is_some() => link = arg,
            "--data" => match args.next() {
                Some(dir) => data = Some(PathBuf::from(dir)),
                None => return wrong(),
            },
            "-h" | "--help" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("Ferrix {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            _ => return wrong(),
        }
    }
    // The library for PulseAudio calls it an error when we hang up.
    let filter = tracing_subscriber::EnvFilter::try_from_env("FERRIX_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,pulseaudio=off"));
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    #[cfg(target_os = "android")]
    log.with_ansi(false).without_time().with_writer(ferrix_android::Log::default).init();
    #[cfg(not(target_os = "android"))]
    log.with_writer(std::io::stderr).init();
    let Some(paths) = paths(data) else {
        eprintln!("There is no home directory. Use --data to name a directory.");
        return ExitCode::FAILURE;
    };
    let address = address(&paths);
    bridge::set_paths(paths);
    bridge::start_hidden(hidden);
    run(&address, &link)
}

fn wrong() -> ExitCode {
    eprintln!("{HELP}");
    ExitCode::from(2)
}

/// Where the Ferrix with these files can be reached by another start. Two with
/// the same files would get in the way of each other.
fn address(paths: &Paths) -> String {
    let _ = std::fs::create_dir_all(&paths.data);
    let dir = paths.data.canonicalize().unwrap_or_else(|_| paths.data.clone());
    let socket = dir.join("running");
    // No system takes longer paths for a socket.
    if let Some(socket) = socket.to_str().filter(|socket| cfg!(unix) && socket.len() < 100) {
        return socket.to_owned();
    }
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    dir.hash(&mut hasher);
    std::env::var_os("USERNAME").hash(&mut hasher);
    format!("ferrix-{:016x}", hasher.finish())
}

fn paths(data: Option<PathBuf>) -> Option<Paths> {
    let downloads = files::downloads();
    if let Some(dir) = data {
        return Some(Paths { settings: dir.join("settings.toml"), data: dir, downloads });
    }
    if let Some(dirs) = system::ask("dirs", &serde_json::json!({})) {
        // (On a phone every app has its own place.)
        let dirs: serde_json::Value = serde_json::from_str(&dirs).ok()?;
        let place = |name: &str| dirs[name].as_str().map(PathBuf::from);
        let data = place("data")?;
        return Some(Paths { settings: data.join("settings.toml"), data, downloads: place("downloads")? });
    }
    let dirs = directories::ProjectDirs::from("chat", "Ferrix", "Ferrix")?;
    Some(Paths {
        settings: dirs.config_dir().join("settings.toml"),
        data: dirs.data_local_dir().to_owned(),
        downloads,
    })
}

fn run(address: &str, link: &str) -> ExitCode {
    // Qt takes it away for itself.
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    bridge::prefer_wayland();
    let mut app = QGuiApplication::new();
    if let Some(mut app) = app.as_mut() {
        app.as_mut().set_application_name(&QString::from("Ferrix"));
        app.as_mut().set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }
    bridge::introduce();
    // A phone never starts an app twice.
    if !cfg!(any(target_os = "android", target_os = "ios")) && bridge::hand_over(address, link, &token) {
        return ExitCode::SUCCESS;
    }
    notify::prepare();
    // The look is in `ui/`; no other style must get in between.
    QQuickStyle::set_style(&QString::from("Basic"));
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        bridge::prepare_engine(engine.as_mut());
        engine.load(&QUrl::from("qrc:/ferrix/ui/Main.qml"));
    }
    let code = app.as_mut().map_or(1, |app| app.exec());
    u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Where Android and iOS begin, see `packaging/mobile/main.cpp`.
// SAFETY: no other library has a function of this name.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn ferrix_main() -> std::ffi::c_int {
    std::ffi::c_int::from(main() != ExitCode::SUCCESS)
}

#[cfg(test)]
mod contrast;
