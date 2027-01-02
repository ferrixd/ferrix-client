//! Whether everything is there for a release, and what is new in it.

use crate::root;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The names of files that a license can have.
const LICENSES: [&str; 5] = ["LICENSE", "LICENSE.md", "LICENSE.txt", "LICENSE-MIT", "COPYING"];

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(root().join(path)).map_err(|error| format!("{path}: {error}"))
}

/// The heading of a version in the list of changes, and what is below it.
fn section<'a>(changes: &'a str, version: &str) -> Option<(&'a str, &'a str)> {
    let from = changes.match_indices("## ").map(|(at, _)| at).find(|&at| {
        (at == 0 || changes[..at].ends_with('\n'))
            && changes[at + 3..].split_whitespace().next() == Some(version)
    })?;
    let (heading, rest) = changes[from + 3..].split_once('\n')?;
    Some((heading.trim(), rest.split("\n## ").next().unwrap_or(rest).trim()))
}

/// The day in a heading such as `1.0.0 (2027-01-31)`.
fn day(heading: &str) -> Option<&str> {
    let day = heading.split_once('(')?.1.strip_suffix(')')?;
    let fits = day.len() == 10
        && day
            .bytes()
            .enumerate()
            .all(|(at, b)| if at == 4 || at == 7 { b == b'-' } else { b.is_ascii_digit() });
    fits.then_some(day)
}

/// The version has to be in the list of changes, and in what stores read.
pub(crate) fn check() -> Result<(), String> {
    let changes = read("CHANGELOG.md")?;
    section(&changes, VERSION).ok_or(format!("CHANGELOG.md says nothing about {VERSION}"))?;
    let store = read("packaging/linux/chat.ferrix.Ferrix.metainfo.xml")?;
    if !store.contains(&format!("<release version=\"{VERSION}\"")) {
        return Err(format!("chat.ferrix.Ferrix.metainfo.xml has no release {VERSION}"));
    }
    Ok(())
}

/// Checks all that a release needs, and gives what is new.
pub(crate) fn notes(tag: &str) -> Result<String, String> {
    check()?;
    if tag.strip_prefix('v') != Some(VERSION) {
        return Err(format!("the tag is {tag}, but Cargo.toml has {VERSION}"));
    }
    if !LICENSES.iter().any(|name| root().join(name).is_file()) {
        return Err("there is no license yet, so nobody may pass the packages on".into());
    }
    let changes = read("CHANGELOG.md")?;
    let (heading, text) = section(&changes, VERSION).ok_or("no changes")?;
    let day = day(heading).ok_or(format!("CHANGELOG.md has no day for {VERSION}: {heading}"))?;
    let store = read("packaging/linux/chat.ferrix.Ferrix.metainfo.xml")?;
    if !store.contains(&format!("<release version=\"{VERSION}\" date=\"{day}\"")) {
        return Err(format!("chat.ferrix.Ferrix.metainfo.xml has another day than {day}"));
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGES: &str = "# Changes\n\n## 1.1.0 (not released yet)\n\n- b\n\n## 1.0.0 (2027-01-31)\n\nText\n\n### New\n\n- a\n";

    #[test]
    fn finds_what_is_new() {
        let (heading, text) = section(CHANGES, "1.0.0").unwrap();
        assert_eq!((day(heading), text), (Some("2027-01-31"), "Text\n\n### New\n\n- a"));
        let (heading, text) = section(CHANGES, "1.1.0").unwrap();
        assert_eq!((day(heading), text), (None, "- b"));
        assert!(section(CHANGES, "1.0").is_none() && section(CHANGES, "New").is_none());
    }

    #[test]
    fn this_version_is_described() {
        check().unwrap();
        assert!(notes("v0.0.1").unwrap_err().contains("the tag is v0.0.1"));
    }
}
