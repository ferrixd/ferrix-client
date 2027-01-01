//! Notifications of the system.

use notify_rust::Notification;

/// How the system knows Ferrix.
#[cfg(any(windows, target_os = "macos"))]
const ID: &str = "chat.ferrix.Ferrix";

/// Tells the system whose notifications will come.
pub(crate) fn prepare() {
    #[cfg(windows)]
    {
        // Without this, Windows shows nothing of a program that no installer
        // has told it about.
        let classes = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let key = classes.create_subkey(format!(r"Software\Classes\AppUserModelId\{ID}"));
        if let Err(error) = key.and_then(|(key, _)| key.set_value("DisplayName", &"Ferrix")) {
            tracing::info!("the system does not learn the name for notifications: {error}");
        }
    }
    // (This fails outside of a bundle, and then another name is shown.)
    #[cfg(target_os = "macos")]
    if let Err(error) = notify_rust::set_application(ID) {
        tracing::info!("the system does not know Ferrix: {error}");
    }
}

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
    #[cfg(windows)]
    notification.app_id(ID);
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
