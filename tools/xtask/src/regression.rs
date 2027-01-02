//! Whether something has become slower.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

/// How much slower something may be. Less cannot be told from the noise of a
/// machine that others use, too.
const LIMIT: f64 = 0.35;

const CRATES: [&str; 2] = ["ferrix-irc", "ferrix-storage"];

#[derive(Deserialize)]
struct Estimates {
    mean: Estimate,
}

#[derive(Deserialize)]
struct Estimate {
    point_estimate: f64,
    confidence_interval: Interval,
}

#[derive(Deserialize)]
struct Interval {
    lower_bound: f64,
}

/// Measures another state of the sources and this one, one after the other on
/// the same machine, and compares them.
pub(crate) fn run(than: &str) -> Result<(), String> {
    let other = crate::target().join("regression");
    if other.exists() {
        crate::run(Command::new("git").args(["worktree", "remove", "--force"]).arg(&other))?;
    }
    crate::run(Command::new("git").args(["worktree", "add", "--detach"]).arg(&other).arg(than))?;
    // What is new has nothing to be compared with.
    let measured: Vec<&str> =
        CRATES.into_iter().filter(|name| other.join("crates").join(name).join("benches").is_dir()).collect();
    let results = crate::target().join("criterion");
    let measure = |from: &Path, how: [&str; 2]| {
        measured.iter().try_for_each(|name| {
            crate::run(
                Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
                    .args(["bench", "--locked", "--manifest-path"])
                    .arg(from.join("Cargo.toml"))
                    .args(["-p", name, "--bench", "*", "--"])
                    .args(how)
                    .env("CARGO_TARGET_DIR", crate::target())
                    .env("CRITERION_HOME", &results),
            )
        })
    };
    let compared = measure(&other, ["--save-baseline", "before"])
        .and_then(|()| measure(&crate::root(), ["--baseline-lenient", "before"]));
    let _ = crate::run(Command::new("git").args(["worktree", "remove", "--force"]).arg(&other));
    compared?;
    if measured.is_empty() {
        println!("{than} has no measurements: there is nothing to compare.");
        return Ok(());
    }

    let mut slower = Vec::new();
    for file in changes(&results) {
        let text = fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        let found: Estimates =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
        let name = file.parent().and_then(Path::parent).and_then(|dir| dir.strip_prefix(&results).ok());
        let name = name.unwrap_or(&file).display();
        println!("{name}: {:+.1} %", found.mean.point_estimate * 100.0);
        if found.mean.confidence_interval.lower_bound > LIMIT {
            slower.push(name.to_string());
        }
    }
    if slower.is_empty() { Ok(()) } else { Err(format!("Much slower than {than}: {}", slower.join(", "))) }
}

/// The files in which criterion says what has changed.
fn changes(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.ends_with("change") {
            all.push(path.join("estimates.json"));
        } else if path.is_dir() {
            all.append(&mut changes(&path));
        }
    }
    all
}
