//! Starts the app to see whether it stays alive.

use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// An interface that does not load ends the app long before.
const LONG_ENOUGH: Duration = Duration::from_secs(10);

pub(crate) fn run(program: &Path) -> Result<(), String> {
    let data = std::env::temp_dir().join(format!("ferrix-smoke-{}", std::process::id()));
    let start = || {
        let mut command = Command::new(program);
        command.arg("--data").arg(&data).stdin(Stdio::null());
        command.env("QT_QUICK_BACKEND", "software").env("QT_FORCE_STDERR_LOGGING", "1");
        if std::env::var_os("QT_QPA_PLATFORM").is_none() {
            command.env("QT_QPA_PLATFORM", "offscreen");
        }
        command.spawn().map_err(|error| format!("{}: {error}", program.display()))
    };
    let mut app = start()?;
    let result = match wait(&mut app)? {
        Some(status) => Err(format!("The app ended by itself: {status}")),
        // One that only shows that a library is missing is alive, too. But a
        // second one reaches only an app that runs.
        None => start().and_then(|mut second| {
            let end = wait(&mut second)?;
            let _ = second.kill();
            let _ = second.wait();
            match end {
                Some(status) if status.success() => Ok(()),
                other => Err(format!("The app does not answer a second start: {other:?}")),
            }
        }),
    };
    let _ = app.kill();
    let _ = app.wait();
    let _ = std::fs::remove_dir_all(&data);
    if result.is_ok() {
        println!("The interface loads.");
    }
    result
}

/// How the program ended, if it did so in time.
fn wait(app: &mut Child) -> Result<Option<ExitStatus>, String> {
    let start = Instant::now();
    while start.elapsed() < LONG_ENOUGH {
        if let Some(status) = app.try_wait().map_err(|error| error.to_string())? {
            return Ok(Some(status));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(None)
}
