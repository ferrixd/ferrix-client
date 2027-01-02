//! What the program is made of, and what the licenses of it ask for.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{copy, output, write};
use crate::doctor;

/// A crate that is in the program.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub(super) struct Crate {
    name: String,
    version: String,
    id: String,
    license: Option<String>,
    source: Option<String>,
    manifest_path: PathBuf,
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Crate>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    name: String,
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

/// The crates as the ports of FreeBSD name them.
pub(super) fn port(lock: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Lock {
        package: Vec<Locked>,
    }
    #[derive(Deserialize)]
    struct Locked {
        name: String,
        version: String,
        source: Option<String>,
    }
    let lock: Lock = toml::from_str(lock).map_err(|error| format!("Cargo.lock: {error}"))?;
    let named = lock.package.iter().filter_map(|one| {
        let (name, version) = (&one.name, &one.version);
        // Our own have no source.
        let git = one.source.as_deref()?.strip_prefix("git+");
        Some(git.map_or_else(|| format!("{name}-{version}"), |git| format!("{name}-{version}@git+{git}")))
    });
    Ok(format!("CARGO_CRATES=\t{}\n", named.collect::<Vec<_>>().join(" \\\n\t\t")))
}

/// Everything that `ferrix-app` has in it on a system, apart from our own.
/// Without a name, that is this one.
pub(super) fn crates(target: Option<&str>) -> Result<Vec<Crate>, String> {
    let host = output(Command::new("rustc").arg("-vV"))?;
    let host = host.lines().find_map(|line| line.strip_prefix("host: ")).ok_or("rustc names no host")?;
    let target = target.unwrap_or(host);
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let text = output(
        Command::new(cargo)
            .args(["metadata", "--locked", "--format-version", "1", "--filter-platform", target])
            .current_dir(crate::root()),
    )?;
    let all: Metadata = serde_json::from_str(&text).map_err(|error| format!("cargo metadata: {error}"))?;
    let needs: BTreeMap<&str, &Node> =
        all.resolve.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let app = all.packages.iter().find(|one| one.name == "ferrix-app").ok_or("there is no ferrix-app")?;
    let (mut seen, mut next) = (BTreeSet::new(), vec![app.id.as_str()]);
    while let Some(id) = next.pop() {
        if !seen.insert(id) {
            continue;
        }
        for dep in needs.get(id).map(|node| node.deps.as_slice()).unwrap_or_default() {
            // Tools for the build, but what they build is in the program.
            let inside = dep.name == "openssl_src" || dep.name == "sqlcipher_src";
            if inside || dep.dep_kinds.iter().any(|kind| kind.kind.is_none()) {
                next.push(&dep.pkg);
            }
        }
    }
    let mut found: Vec<Crate> = all
        .packages
        .iter()
        .filter(|one| seen.contains(one.id.as_str()) && one.source.is_some())
        .cloned()
        .collect();
    found.sort();
    Ok(found)
}

/// A list of the parts in the format of `CycloneDX`.
pub(super) fn bill(crates: &[Crate]) -> Result<String, String> {
    let mut parts: Vec<Value> = crates
        .iter()
        .map(|one| {
            json!({
                "type": "library",
                "bom-ref": one.id,
                "name": one.name,
                "version": one.version,
                "purl": format!("pkg:cargo/{}@{}", one.name, one.version),
                "licenses": one.license.as_ref().map(|license| json!([{ "expression": expression(license) }]))
                    .unwrap_or_else(|| json!([])),
            })
        })
        .collect();
    let mut other = |name: &str, version: Option<String>, license: &str| {
        let mut part = json!({ "type": "library", "name": name, "licenses": [{ "expression": license }] });
        if let Some(version) = version {
            part["version"] = version.into();
        }
        parts.push(part);
    };
    other("Qt", doctor::qmake_query("QT_VERSION"), "LGPL-3.0-only");
    other("libvpx", doctor::vpx(), "BSD-3-Clause");
    let bill = json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": { "type": "application", "name": "ferrix", "version": super::VERSION,
                "licenses": [{ "expression": env!("CARGO_PKG_LICENSE") }] },
        },
        "components": parts,
    });
    serde_json::to_string_pretty(&bill).map_err(|error| error.to_string())
}

/// Some old crates write `MIT/Apache-2.0`.
fn expression(license: &str) -> String {
    license.split('/').map(str::trim).collect::<Vec<_>>().join(" OR ")
}

/// Puts the licenses of everything that is in the package into a directory.
/// With `all`, Qt and other libraries are in it, too.
pub(super) fn put(dir: &Path, all: bool, target: Option<&str>) -> Result<(), String> {
    for name in ["LICENSE-MIT", "LICENSE-APACHE"] {
        copy(&crate::root().join(name), &dir.join(format!("{name}.txt")))?;
    }
    write(&dir.join("THIRD-PARTY.txt"), notices(&crates(target)?))?;
    if !all {
        return Ok(());
    }
    let source = crate::root().join("packaging/licenses");
    for name in ["GPL-3.0.txt", "LGPL-3.0.txt", "libvpx.txt"] {
        copy(&source.join(name), &dir.join(name))?;
    }
    let version = doctor::qmake_query("QT_VERSION").unwrap_or_default();
    write(
        &dir.join("Qt.txt"),
        format!(
            "Ferrix uses Qt {version}, unchanged, under the LGPL 3.0 (see LGPL-3.0.txt and GPL-3.0.txt).\n\
             Its source code: https://download.qt.io/archive/qt/\n\n\
             Qt is in files of its own, and can be replaced with another build of it.\n"
        ),
    )
}

/// The texts of all licenses, each with the crates that it is for.
fn notices(crates: &[Crate]) -> String {
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut list = String::new();
    for one in crates {
        let name = format!("{} {}", one.name, one.version);
        let license = one.license.as_deref().unwrap_or("see below");
        list += &format!("{name}: {license}\n");
        for file in one.manifest_path.parent().map(|dir| found(dir, 3)).unwrap_or_default() {
            let Ok(bytes) = fs::read(&file) else { continue };
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").trim().to_owned();
            let names = texts.entry(text).or_default();
            if !names.contains(&name) {
                names.push(name.clone());
            }
        }
    }
    let mut all = format!("Ferrix contains these parts made by others:\n\n{list}");
    all += "The names of the emoji, from CLDR 48 (Unicode, Inc.): Unicode-3.0, with the same text as the crates of icu\n";
    for (text, names) in texts.iter().filter(|(text, _)| !text.is_empty()) {
        all += &format!("\n{}\n{}:\n\n{text}\n", "=".repeat(78), names.join(", "));
    }
    all
}

/// The files with licenses in the source of a crate, also of what is in C.
fn found(dir: &Path, depth: u8) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_uppercase();
        let source = path.extension().is_some_and(|extension| extension == "rs" || extension == "html");
        if path.is_dir() {
            if depth > 0 && !matches!(name.as_str(), "TARGET" | "TESTS" | "TEST") {
                all.extend(found(&path, depth - 1));
            }
        } else if !source
            && ["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE"]
                .iter()
                .any(|start| name.starts_with(start))
        {
            all.push(path);
        }
    }
    all.sort();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_forgotten() {
        let crates = crates(None).unwrap();
        let has = |name: &str| crates.iter().any(|one| one.name == name);
        assert!(has("rustls") && has("openssl-src"));
        // Of this project, and only for tests and builds.
        assert!(!has("ferrix-core") && !has("bindgen"));
        // What needs another look before it goes to others.
        let strict = |license: &str| license.contains("GPL") && !license.contains("OR");
        for one in &crates {
            let license = expression(one.license.as_deref().unwrap_or_default());
            assert!(!license.is_empty() && !strict(&license), "{} has the license {license:?}", one.name);
        }
        let notices = notices(&crates);
        assert!(notices.contains("ZETETIC LLC"));
        assert!(notices.contains("Apache License"));
        let bill: Value = serde_json::from_str(&bill(&crates).unwrap()).unwrap();
        assert!(bill["components"].as_array().unwrap().len() >= crates.len());
    }

    #[test]
    fn old_licenses_are_expressions() {
        assert_eq!(expression("MIT/Apache-2.0"), "MIT OR Apache-2.0");
        assert_eq!(expression("MIT"), "MIT");
    }
}
