//! Compares `docs/compatibility` with the code.

use std::collections::BTreeMap;
use std::fs;

use ferrix_irc::caps::{KNOWN, Support};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capabilities {
    capability: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Features {
    feature: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    state: State,
    #[serde(rename = "note")]
    _note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum State {
    Planned,
    Implemented,
    Tested,
    Interoperable,
    NotApplicable,
}

#[derive(Deserialize)]
struct Release {
    capabilities: Offered,
}

#[derive(Deserialize)]
struct Offered {
    always: Vec<String>,
    conditional: Vec<String>,
}

fn read<T: for<'de> Deserialize<'de>>(name: &str) -> Result<T, String> {
    let path = crate::root().join("docs/compatibility").join(name);
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    toml::from_str(&text).map_err(|error| format!("{name}: {error}"))
}

pub(crate) fn check() -> Result<(), String> {
    let mut wrong = Vec::new();
    let Capabilities { capability } = read("capabilities.toml")?;
    let Features { feature } = read("features.toml")?;
    if feature.is_empty() {
        wrong.push("features.toml is empty".to_owned());
    }
    let listed: BTreeMap<&str, State> = capability.iter().map(|c| (c.name.as_str(), c.state)).collect();
    if listed.len() != capability.len() {
        wrong.push("capabilities.toml has a capability twice".to_owned());
    }
    for known in KNOWN {
        match listed.get(known.name) {
            None => wrong.push(format!("capabilities.toml lacks {}", known.name)),
            Some(state)
                if (*state == State::Planned) != (known.support == Support::NotYet)
                    || (*state == State::NotApplicable) != (known.support == Support::Unwanted) =>
            {
                wrong.push(format!(
                    "{} is {state:?} in capabilities.toml, and {:?} in the code",
                    known.name, known.support
                ));
            }
            Some(_) => {}
        }
    }
    let unknown = listed.keys().filter(|name| KNOWN.iter().all(|known| known.name != **name));
    wrong.extend(unknown.map(|name| format!("the code does not know {name}")));
    let Release { capabilities } = read("ferrixd-1.18.0.toml")?;
    for name in capabilities.always.iter().chain(&capabilities.conditional) {
        if !listed.contains_key(name.as_str()) {
            wrong.push(format!("ferrixd 1.18.0 offers {name}, which capabilities.toml lacks"));
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_files_fit_the_code() {
        super::check().unwrap();
    }
}
