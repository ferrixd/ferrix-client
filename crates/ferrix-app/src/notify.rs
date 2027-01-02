//! Notifications of the system.

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod bus;

/// How the system knows Ferrix.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) const ID: &str = "chat.ferrix.Ferrix";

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
/// when the person clicks it, with what the system gives for coming to the
/// front; that may be empty.
pub(crate) fn show(
    conversation: String,
    title: String,
    body: &str,
    chosen: impl FnOnce(String) + Send + 'static,
) {
    // Some systems understand markup in the body.
    let mut text = String::new();
    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
        ferrix_irc::format::escape(body, &mut text);
    } else {
        text.push_str(body);
    }
    // The bus may be slow, and waiting for the click takes as long as it is shown.
    let started = std::thread::Builder::new()
        .name("ferrix-notification".into())
        .spawn(move || run(conversation, &title, &text, chosen));
    if let Err(error) = started {
        tracing::warn!("no notification: {error}");
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn run(conversation: String, title: &str, body: &str, chosen: impl FnOnce(String)) {
    match bus::show(conversation, title, body) {
        Ok(Some(token)) => chosen(token),
        Ok(None) => {}
        Err(error) => tracing::info!("no notification: {error}"),
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn run(_conversation: String, title: &str, body: &str, _chosen: impl FnOnce(String)) {
    let mut notification = notify_rust::Notification::new();
    #[cfg(windows)]
    notification.app_id(ID);
    notification.appname("Ferrix").summary(title).body(body);
    // The crate cannot tell about clicks on these systems.
    if let Err(error) = notification.show() {
        tracing::info!("no notification: {error}");
    }
}

// There is no such thing without the help of Java, see `bridge.rs`.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn run(_conversation: String, _title: &str, _body: &str, _chosen: impl FnOnce(String)) {}
