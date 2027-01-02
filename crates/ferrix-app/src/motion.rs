//! Whether the person has asked the system for less motion.

/// Looks it up. This may take a moment.
pub(crate) fn is_reduced() -> bool {
    system().unwrap_or(false)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn system() -> Option<bool> {
    use futures_lite::future::block_on;
    use zbus::{Connection, OwnedVariant, Variant};

    // Every desktop has its own word for it; the first is the common one.
    const WORDS: [(&str, &str); 3] = [
        ("org.freedesktop.appearance", "reduced-motion"),
        ("org.gnome.desktop.interface", "enable-animations"),
        ("org.kde.kdeglobals.KDE", "AnimationDurationFactor"),
    ];
    /// The value, out of the boxes it may be in.
    fn is_less(value: &Variant<'_>) -> bool {
        match value {
            Variant::Variant(inner) => is_less(inner),
            Variant::U32(reduced) => *reduced == 1,
            Variant::Bool(animations) => !animations,
            Variant::Str(factor) => factor.parse::<f64>().is_ok_and(|factor| factor <= 0.0),
            _ => false,
        }
    }
    block_on(async {
        let bus = Connection::session().await.ok()?;
        for words in &WORDS {
            let portal = Some("org.freedesktop.portal.Desktop");
            let (path, interface) = ("/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings");
            let Ok(answer) = bus.call_method(portal, path, Some(interface), "Read", words).await else {
                continue;
            };
            if answer.body().deserialize::<OwnedVariant>().is_ok_and(|value| is_less(&value)) {
                return Some(true);
            }
        }
        Some(false)
    })
}

#[cfg(windows)]
fn system() -> Option<bool> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let desktop = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Control Panel\Desktop").ok()?;
    // One bit for each effect; this one is for what moves inside of windows.
    let mask = desktop.get_raw_value("UserPreferencesMask").ok()?;
    Some(mask.bytes.get(4)? & 0b10 == 0)
}

#[cfg(target_os = "macos")]
fn system() -> Option<bool> {
    let mut command = std::process::Command::new("/usr/bin/defaults");
    let answer = command.args(["read", "com.apple.universalaccess", "reduceMotion"]).output().ok()?;
    Some(answer.stdout.trim_ascii() == b"1")
}

// Android says it with the rest about the device.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn system() -> Option<bool> {
    None
}
