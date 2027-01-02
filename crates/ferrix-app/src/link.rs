//! Links that lead to a server or a channel: `irc://` and `ircs://`.

use serde::Serialize;

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Place {
    pub host: String,
    pub port: u16,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Channel {
    pub name: String,
    /// Empty if the link has none.
    pub key: String,
}

/// More channels than this are not taken from one link.
const MOST: usize = 10;

/// Reads a link from outside. What makes no sense in it is left out, and the
/// person is asked before anything happens.
pub(crate) fn read(text: &str) -> Option<Place> {
    let url = url::Url::parse(text.trim()).ok()?;
    if !matches!(url.scheme(), "irc" | "ircs") {
        return None;
    }
    let host = url.host_str()?.trim_matches(['[', ']']);
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || "-.:_".contains(c)) {
        return None;
    }
    // A link must not talk anybody into a connection without TLS: where it
    // means the usual port without it, the usual one with it is taken.
    let port = url.port().filter(|port| *port != 6667 && *port != 0).unwrap_or(6697);
    // Many write `irc://host/#channel`, though `#` begins something else there.
    let path = url.path().trim_start_matches('/');
    let named = match url.fragment() {
        Some(rest) if path.is_empty() => format!("#{rest}"),
        _ => path.to_owned(),
    };
    let key = url.query().map(|query| query.strip_prefix("key=").unwrap_or(query)).and_then(decode);
    let (names, keys) = (decode(&named)?, key.unwrap_or_default());
    let (names, keys) = (names.split(','), keys.split(',').chain(std::iter::repeat("")));
    let channels = names.zip(keys).filter_map(|(name, key)| {
        // After these come words of the scheme, and no channels.
        let plain = |text: &str| text.len() <= 200 && !text.chars().any(|c| c.is_control() || c == ' ');
        if name.is_empty() || !plain(name) || matches!(name, "isnick" | "needkey" | "needpass") {
            return None;
        }
        let name = if name.starts_with(['#', '&', '+', '!']) { name.to_owned() } else { format!("#{name}") };
        let key = if plain(key) && !key.starts_with(':') { key.to_owned() } else { String::new() };
        Some(Channel { name, key })
    });
    Some(Place { host: host.to_ascii_lowercase(), port, channels: channels.take(MOST).collect() })
}

/// Undoes `%23`.
fn decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut all = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            all.push(byte);
            continue;
        }
        let digit =
            |byte: Option<u8>| char::from(byte?).to_digit(16).and_then(|digit| u8::try_from(digit).ok());
        let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
        all.push(high << 4 | low);
    }
    String::from_utf8(all).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        read(text).unwrap().channels.into_iter().map(|channel| channel.name).collect()
    }

    #[test]
    fn links_lead_to_channels() {
        let place = read("ircs://Irc.Example.org:7000/rust,%23caf%C3%A9?geheim").unwrap();
        assert_eq!((place.host.as_str(), place.port), ("irc.example.org", 7000));
        let channel = |name: &str, key: &str| Channel { name: name.into(), key: key.into() };
        assert_eq!(place.channels, [channel("#rust", "geheim"), channel("#café", "")]);
        assert_eq!(names("irc://a.b/#rust"), ["#rust"]);
        assert_eq!(names("irc://a.b/##rust"), ["##rust"]);
        assert_eq!(names("irc://a.b"), Vec::<String>::new());
        assert_eq!(read("irc://a.b:6667/x").unwrap().port, 6697);
        assert_eq!(read("ircs://[::1]/x").unwrap().host, "::1");
    }

    #[test]
    fn nothing_slips_in() {
        assert_eq!(names("irc://a.b/x%0D%0AQUIT,y%20z,ok,isnick"), ["#ok"]);
        for text in ["https://a.b/x", "irc:///x", "irc://a%20b/x", "", "--data"] {
            assert_eq!(read(text), None, "{text}");
        }
        assert_eq!(read("irc://a.b/x?a%20b").unwrap().channels[0].key, "");
    }

    proptest::proptest! {
        #[test]
        fn no_link_brings_a_line_of_its_own(text in "ircs?://[a-z.%0-9\\[\\]:]{0,20}/[#a-z,?&%0-9=\r\n ]{0,40}") {
            for channel in read(&text).into_iter().flat_map(|place| place.channels) {
                let all = channel.name + &channel.key;
                proptest::prop_assert!(!all.contains([' ', '\r', '\n', '\0']), "{all:?}");
            }
        }
    }
}
