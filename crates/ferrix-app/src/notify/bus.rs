//! Notifications over D-Bus, as the desktops on Linux and BSD have them.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use futures_lite::StreamExt as _;
use zbus::Variant;
use zbus::proxy::Proxy;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The last notification of each conversation.
static SHOWN: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Mutex::default);

/// Shows it, and waits until it is gone. Returns something if the person chose
/// it: the token that lets a window come to the front, or nothing in it.
pub(super) fn show(conversation: String, title: &str, body: &str) -> Result<Option<String>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().build().map_err(|error| error.to_string())?;
    runtime.block_on(talk(conversation, title, body)).map_err(|error| error.to_string())
}

async fn talk(conversation: String, title: &str, body: &str) -> zbus::Result<Option<String>> {
    let connection = zbus::Connection::session().await?;
    let proxy = Proxy::new(&connection, NAME, PATH, NAME).await?;
    // From before it is there: some answer at once.
    let mut signals = proxy.receive_all_signals().await?;
    let older = SHOWN.lock().unwrap_or_else(PoisonError::into_inner).get(&conversation).copied();
    let hints = HashMap::from([
        ("category", Variant::from("im.received")),
        ("desktop-entry", Variant::from(super::ID)),
    ]);
    let what = (
        "Ferrix",
        older.unwrap_or(0),
        super::ID,
        title,
        body,
        ["default", "Open"].as_slice(),
        hints,
        // As long as the system thinks is right.
        -1_i32,
    );
    let id: u32 = proxy.call("Notify", &what).await?;
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner).insert(conversation, id);

    let mut token = String::new();
    while let Some(signal) = signals.next().await {
        let header = signal.header();
        let body = signal.body();
        match header.member().map(|name| name.as_str()) {
            // This one comes first, if the desktop has it.
            Some("ActivationToken") => {
                if let Ok((about, text)) = body.deserialize::<(u32, String)>()
                    && about == id
                {
                    token = text;
                }
            }
            Some("ActionInvoked") => {
                if let Ok((about, action)) = body.deserialize::<(u32, String)>()
                    && about == id
                    && action == "default"
                {
                    return Ok(Some(token));
                }
            }
            Some("NotificationClosed")
                if body.deserialize::<(u32, u32)>().is_ok_and(|(about, _)| about == id) =>
            {
                return Ok(None);
            }
            _ => {}
        }
    }
    Ok(None)
}
