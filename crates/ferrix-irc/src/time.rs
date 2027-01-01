//! Times as IRCv3 writes them, as milliseconds since 1970.

use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{OffsetDateTime, UtcOffset};

/// Reads a `time` tag such as `2026-12-31T23:59:59.000Z`.
#[must_use]
pub fn parse(value: &str) -> Option<i64> {
    let time = OffsetDateTime::parse(value, &Rfc3339).ok()?;
    i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok()
}

/// Writes a time the way `CHATHISTORY` and `MARKREAD` want it.
#[must_use]
pub fn render(ms: i64) -> String {
    let format = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(UtcOffset::UTC)
        .format(format)
        .unwrap_or_default()
}

/// Now.
#[must_use]
pub fn now() -> i64 {
    let nanos = OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let text = "2026-12-31T23:59:59.042Z";
        assert_eq!(render(parse(text).unwrap()), text);
        assert_eq!(parse("yesterday"), None);
        assert_eq!(render(0), "1970-01-01T00:00:00.000Z");
    }
}
