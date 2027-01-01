//! Starts the app to see whether it stays alive.

use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// An interface that does not load ends the app long before.
const LONG_ENOUGH: Duration = Duration::from_secs(10);

pub(crate) fn run(program: &Path) -> Result<(), String> {
    let data = std::env::temp_dir().join(format!("ferrix-smoke-{}", std::process::id()));
    let mut command = Command::new(program);
    command.arg("--data").arg(&data).stdin(Stdio::null());
    command.env("QT_QUICK_BACKEND", "software").env("QT_FORCE_STDERR_LOGGING", "1");
    if std::env::var_os("QT_QPA_PLATFORM").is_none() {
        command.env("QT_QPA_PLATFORM", "offscreen");
    }
    let mut app = command.spawn().map_err(|error| format!("{}: {error}", program.display()))?;
    let start = Instant::now();
    let result = loop {
        match app.try_wait() {
            Ok(Some(status)) => break Err(format!("The app ended by itself: {status}")),
            Err(error) => break Err(error.to_string()),
            Ok(None) if start.elapsed() > LONG_ENOUGH => break Ok(()),
            Ok(None) => thread::sleep(Duration::from_millis(100)),
        }
    };
    let _ = app.kill();
    let _ = app.wait();
    let _ = std::fs::remove_dir_all(&data);
    if result.is_ok() {
        println!("The interface loads.");
    }
    result
}
