//! Time zones, for the local time of somebody else.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The minutes that are added to UTC now in a zone such as `Europe/Berlin`.
pub(crate) fn offset(zone: &str) -> Option<i32> {
    let zone = TimeZone::get(zone).ok()?;
    Some(zone.to_offset(Timestamp::now()).seconds() / 60)
}

/// The name of the zone this device is in, if it has one.
pub(crate) fn here() -> Option<String> {
    TimeZone::system().iana_name().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_zones() {
        assert_eq!(offset("UTC"), Some(0));
        assert_eq!(offset("Asia/Kolkata"), Some(330));
        assert!(matches!(offset("Europe/Berlin"), Some(60 | 120)));
        assert_eq!(offset("../../etc/passwd"), None);
    }
}
