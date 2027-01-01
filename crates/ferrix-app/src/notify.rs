//! Notifications of the system.

use notify_rust::Notification;

/// Shows a notification. A newer one about the same conversation takes the
/// place of the older one, where the system can do that. `chosen` is called
/// when the person clicks it.
pub(crate) fn show(conversation: String, title: String, body: &str, chosen: impl FnOnce() + Send + 'static) {
    let mut notification = Notification::new();
    // Some systems understand markup in the body.
    let mut escaped = String::new();
    if cfg!(all(unix, not(target_os = "macos"))) {
        ferrix_irc::format::escape(body, &mut escaped);
    } else {
        escaped.push_str(body);
    }
    notification.appname("Ferrix").summary(&title).body(&escaped);
    // The bus may be slow, and waiting for the click takes as long as it is shown.
    let started = std::thread::Builder::new()
        .name("ferrix-notification".into())
        .spawn(move || run(notification, conversation, chosen));
    if let Err(error) = started {
        tracing::warn!("no notification: {error}");
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn run(mut notification: Notification, conversation: String, chosen: impl FnOnce()) {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex, PoisonError};
    static SHOWN: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Mutex::default);

    notification.action("default", "Open").hint(notify_rust::Hint::Category("im.received".into()));
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&id) = shown.get(&conversation) {
        notification.id(id);
    }
    match notification.show() {
        Ok(handle) => {
            shown.insert(conversation, handle.id());
            drop(shown);
            handle.wait_for_action(|action| {
                if action == "default" {
                    chosen();
                }
            });
        }
        Err(error) => tracing::info!("no notification: {error}"),
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn run(notification: Notification, _conversation: String, _chosen: impl FnOnce()) {
    // The crate cannot tell about clicks on these systems.
    if let Err(error) = notification.show() {
        tracing::info!("no notification: {error}");
    }
}
