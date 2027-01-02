//! A key that is held to talk, also while another program is in front.
//!
//! Under Wayland no program sees the keys of others. Instead the desktop
//! listens for it, after it has asked the person which key that is to be.

use tokio::sync::oneshot;

/// The desktop listens until this is dropped.
pub(crate) struct Held(#[expect(dead_code)] oneshot::Sender<()>);

impl Held {
    /// Asks the desktop. `tell` learns whether the key is down; where there is
    /// no such desktop, that never happens.
    pub(crate) fn start(title: String, tell: impl Fn(bool) + Send + 'static) -> Self {
        let (sender, ended) = oneshot::channel();
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        std::thread::spawn(move || {
            use futures_lite::FutureExt as _;
            let listen = async {
                if let Err(error) = portal::listen(&title, &tell).await {
                    tracing::info!("the desktop does not listen for a key: {error}");
                }
            };
            let end = async {
                let _ = ended.await;
            };
            futures_lite::future::block_on(listen.or(end));
        });
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        drop((title, tell, ended));
        Self(sender)
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal {
    use std::collections::HashMap;

    use futures_lite::StreamExt as _;
    use zbus::proxy::Proxy;
    use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

    const NAME: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const KEY: &str = "talk";

    type Options<'a> = HashMap<&'a str, Variant<'a>>;

    /// Waits for the answer to a request. The person may have to choose first.
    async fn answer(
        bus: &Connection,
        token: &str,
        ask: impl AsyncFnOnce() -> zbus::Result<()>,
    ) -> zbus::Result<HashMap<String, OwnedVariant>> {
        let me = bus.unique_name().map(|name| name.trim_start_matches(':').replace('.', "_"));
        let path = format!("{PATH}/request/{}/{token}", me.unwrap_or_default());
        let request = Proxy::new(bus, NAME, path, "org.freedesktop.portal.Request").await?;
        // From before it is there: some answer at once.
        let mut answers = request.receive_signal("Response").await?;
        ask().await?;
        let answer = answers.next().await.ok_or_else(|| zbus::Error::Failure("no answer".into()))?;
        let (code, found) = answer.body().deserialize::<(u32, HashMap<String, OwnedVariant>)>()?;
        if code == 0 { Ok(found) } else { Err(zbus::Error::Failure("the person does not want it".into())) }
    }

    pub(super) async fn listen(title: &str, tell: &impl Fn(bool)) -> zbus::Result<()> {
        let bus = Connection::session().await?;
        // Who is not in a sandbox has to say who it is. Older desktops do not
        // know this, and do not need it.
        let host = Proxy::new(&bus, NAME, PATH, "org.freedesktop.host.portal.Registry").await?;
        let _ = host.call::<_, _, ()>("Register", &(crate::notify::ID, Options::new())).await;

        let keys = Proxy::new(&bus, NAME, PATH, "org.freedesktop.portal.GlobalShortcuts").await?;
        let options = Options::from([
            ("handle_token", Variant::from("ferrix_session")),
            ("session_handle_token", Variant::from("ferrix_talk")),
        ]);
        let ask = async || keys.call::<_, _, OwnedObjectPath>("CreateSession", &(options,)).await.map(drop);
        let found = answer(&bus, "ferrix_session", ask).await?;
        let session = match found.get("session_handle").map(|handle| &**handle) {
            Some(Variant::Str(path)) => path.to_string(),
            _ => return Err(zbus::Error::Failure("no session".into())),
        };
        let session =
            ObjectPath::try_from(session).map_err(|error| zbus::Error::Failure(error.to_string()))?;

        let mut signals = keys.receive_all_signals().await?;
        let wanted = [(KEY, Options::from([("description", Variant::from(title))]))];
        let options = Options::from([("handle_token", Variant::from("ferrix_bind"))]);
        let ask = async || {
            let what = (&session, wanted.as_slice(), "", options);
            keys.call::<_, _, OwnedObjectPath>("BindShortcuts", &what).await.map(drop)
        };
        answer(&bus, "ferrix_bind", ask).await?;

        while let Some(signal) = signals.next().await {
            let header = signal.header();
            let down = match header.member().map(|name| name.as_str()) {
                Some("Activated") => true,
                Some("Deactivated") => false,
                _ => continue,
            };
            let body = signal.body();
            let Ok((of, key, _, _)) =
                body.deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
            else {
                continue;
            };
            if of.as_str() == session.as_str() && key == KEY {
                tell(down);
            }
        }
        Ok(())
    }
}
