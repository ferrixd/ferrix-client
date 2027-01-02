//! The two types that QML sees.
//!
//! [`qobject::Core`] has the state as JSON and takes requests as JSON;
//! [`qobject::RowModel`] is a list of rows, each one JSON value. The QML
//! singleton `Ferrix` is the only one that uses them.

// The code that cxx-qt generates, and the calls of methods of Qt.
#![allow(unsafe_code, unreachable_pub)]

use std::pin::Pin;
use std::sync::{Mutex, OnceLock, PoisonError};

use cxx_qt::{CxxQtThread, CxxQtType as _, Threading as _};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use ferrix_core::bots;
use tokio::sync::mpsc;

use crate::presenter::{List, Part, Paths, Presenter, Screen};
use crate::request::Request;
use crate::rows::{Row, Step, apply};

#[cxx_qt::bridge]
pub(crate) mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
        include!("cxx-qt-lib/qqmlapplicationengine.h");
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;
    }

    #[namespace = "ferrix"]
    unsafe extern "C++" {
        include!("engine.h");

        #[cxx_name = "prepareEngine"]
        fn prepare_engine(engine: Pin<&mut QQmlApplicationEngine>);
        #[cxx_name = "useLanguage"]
        fn show_language(language: &QString);

        include!("desktop.h");

        /// Gives a link to the Ferrix that already runs with these files. If
        /// there is none, this one listens from now on.
        #[cxx_name = "handOver"]
        fn hand_over(address: &QString, link: &QString, token: &QString) -> bool;
        /// Tells the desktop who this is.
        fn introduce();
        /// Chooses Wayland where there is one. Before everything else of Qt.
        #[cxx_name = "preferWayland"]
        fn prefer_wayland();

        include!("pictures.h");

        /// Shows a picture of a call wherever one of this name is wanted. An
        /// empty one takes it away.
        #[cxx_name = "showPicture"]
        fn show_picture(name: &str, width: u32, height: u32, rgbx: &[u8]);

        /// The pixels of such a picture, and its size; empty if there is none.
        #[cxx_name = "copyPicture"]
        fn copy_picture(name: &str, width: &mut u32, height: &mut u32) -> Vec<u8>;
    }

    extern "RustQt" {
        /// The state of the app, and the way to change it.
        #[qobject]
        #[qml_element]
        #[qproperty(QString, overview)]
        #[qproperty(QString, current)]
        #[qproperty(QString, everywhere)]
        #[qproperty(QString, settings)]
        #[qproperty(QString, bots)]
        #[qproperty(QString, uploads)]
        #[qproperty(QString, calls)]
        type Core = super::CoreRust;

        /// Something happened that is not part of the state.
        #[qsignal]
        fn happened(self: Pin<&mut Core>, json: QString);

        /// Begins to work. Called once, when all lists are there.
        #[qinvokable]
        fn start(self: Pin<&mut Core>);

        /// Asks for something; see `request.rs`.
        #[qinvokable]
        fn request(self: &Core, json: &QString);

        /// What is wrong with a text before it is sent, or nothing.
        #[qinvokable]
        fn check(self: &Core, text: &QString) -> QString;

        /// Why a server would refuse a field of a profile, or nothing.
        #[qinvokable]
        #[cxx_name = "checkField"]
        fn check_field(self: &Core, key: &QString, value: &QString) -> QString;

        /// The name of the time zone of this device.
        #[qinvokable]
        #[cxx_name = "timeZone"]
        fn time_zone(self: &Core) -> QString;

        /// Shows a notification of the system. A click on it opens the
        /// conversation.
        #[qinvokable]
        fn notify(self: &Core, conversation: &QString, title: &QString, body: &QString, direct: bool);

        /// Asks the phone for something; see `system.rs`. Nothing if this is
        /// none.
        #[qinvokable]
        fn device(self: &Core, what: &QString, json: &QString) -> QString;

        /// Where a link from outside leads, as JSON.
        #[qinvokable]
        #[cxx_name = "readLink"]
        fn read_link(self: &Core, link: &QString) -> QString;

        /// A password that the person only writes down, or nothing if that
        /// fails.
        #[qinvokable]
        #[cxx_name = "recoveryCode"]
        fn recovery_code(self: &Core) -> QString;

        /// A QR code with this text, as the address of a picture.
        #[qinvokable]
        #[cxx_name = "drawCode"]
        fn draw_code(self: &Core, text: &QString) -> QString;

        /// Whether Ferrix should begin without a window.
        #[qinvokable]
        #[cxx_name = "startsHidden"]
        fn starts_hidden(self: &Core) -> bool;

        /// Whether fingers use it and no mouse.
        #[qinvokable]
        fn touch(self: &Core) -> bool;

        /// Lets the device shake shortly, if it can.
        #[qinvokable]
        fn buzz(self: &Core);

        /// Whether Ferrix starts with the system: `on`, `off`, or `no` if that
        /// is not possible.
        #[qinvokable]
        fn autostart(self: &Core) -> QString;

        #[qinvokable]
        #[cxx_name = "setAutostart"]
        fn set_autostart(self: &Core, on: bool) -> QString;

        /// Shows all texts in this language.
        #[qinvokable]
        #[cxx_name = "useLanguage"]
        fn use_language(self: &Core, language: &QString);

        /// The commands that start like this, as JSON.
        #[qinvokable]
        fn commands(self: &Core, start: &QString) -> QString;
    }

    extern "RustQt" {
        /// A list of rows.
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        type RowModel = super::RowModelRust;

        /// Says which list this is.
        #[qinvokable]
        fn attach(self: Pin<&mut RowModel>, list: &QString);

        /// How many rows there are.
        #[qinvokable]
        fn size(self: &RowModel) -> i32;

        /// The position of a row, or -1.
        #[qinvokable]
        fn find(self: &RowModel, key: &QString) -> i32;

        /// What a row shows, or nothing.
        #[qinvokable]
        fn get(self: &RowModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &RowModel, parent: &QModelIndex) -> i32;

        #[qinvokable]
        #[cxx_override]
        fn data(self: &RowModel, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &RowModel) -> QHash_i32_QByteArray;
    }

    // SAFETY: these are methods of QAbstractItemModel with just these types.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        fn begin_insert_rows(self: Pin<&mut RowModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut RowModel>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        fn begin_remove_rows(self: Pin<&mut RowModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut RowModel>);
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut RowModel>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut RowModel>);
        #[inherit]
        fn index(self: &RowModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[qsignal]
        #[inherit]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut RowModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );
    }

    impl cxx_qt::Threading for Core {}
    impl cxx_qt::Threading for RowModel {}
}

/// The only role of a row. 256 is `Qt::UserRole`.
const JSON: i32 = 256;

/// Whether to begin without a window.
static HIDDEN: OnceLock<bool> = OnceLock::new();

static PATHS: OnceLock<Paths> = OnceLock::new();

/// The lists that have said where they are, until the presenter takes them.
static MODELS: Mutex<Vec<(List, CxxQtThread<qobject::RowModel>)>> = Mutex::new(Vec::new());

/// Prepares the engine that will load the interface.
pub(crate) fn prepare_engine(engine: Pin<&mut cxx_qt_lib::QQmlApplicationEngine>) {
    qobject::prepare_engine(engine);
}

/// Says where the files are. Called once, before there is any QML.
pub(crate) fn set_paths(paths: Paths) {
    let _ = PATHS.set(paths);
}

pub(crate) fn start_hidden(hidden: bool) {
    let _ = HIDDEN.set(hidden);
}

pub(crate) use qobject::{introduce, prefer_wayland};

/// Gives a link to the Ferrix that already runs, if there is one. The token
/// lets its window come to the front.
pub(crate) fn hand_over(address: &str, link: &str, token: &str) -> bool {
    qobject::hand_over(&QString::from(address), &QString::from(link), &QString::from(token))
}

#[derive(Default)]
pub struct CoreRust {
    overview: QString,
    current: QString,
    everywhere: QString,
    settings: QString,
    bots: QString,
    uploads: QString,
    calls: QString,
    requests: Option<mpsc::UnboundedSender<Request>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CoreRust {
    fn drop(&mut self) {
        // Without a sender the presenter ends, and with it the connections.
        crate::system::hang_up();
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl qobject::Core {
    fn start(mut self: Pin<&mut Self>) {
        let Some(paths) = PATHS.get().filter(|_| self.requests.is_none()) else { return };
        let models = std::mem::take(&mut *MODELS.lock().unwrap_or_else(PoisonError::into_inner));
        let screen = QtScreen { core: self.qt_thread(), models };
        let (requests, receiver) = mpsc::unbounded_channel();
        // The system speaks as the interface does, or as the presenter.
        let (to, core) = (requests.clone(), self.qt_thread());
        crate::system::listen(move |json| match serde_json::from_str::<Request>(&json) {
            Ok(request) => drop(to.send(request)),
            Err(_) => drop(core.queue(move |core| core.happened(QString::from(&json)))),
        });
        let presenter = Presenter::new(screen, paths.clone());
        let thread = std::thread::Builder::new().name("ferrix-presenter".into()).spawn(move || {
            match tokio::runtime::Builder::new_current_thread().build() {
                Ok(runtime) => runtime.block_on(presenter.run(receiver)),
                Err(error) => tracing::error!("the app cannot start: {error}"),
            }
        });
        let rust = self.as_mut().rust_mut();
        let rust = rust.get_mut();
        rust.requests = Some(requests);
        rust.thread = thread.ok();
    }

    fn request(&self, json: &QString) {
        match serde_json::from_str(&json.to_string()) {
            Ok(request) => {
                if let Some(requests) = &self.requests {
                    let _ = requests.send(request);
                }
            }
            // The text may have a password in it, and is not part of this.
            Err(error) => tracing::error!("a request of the interface is wrong: {error}"),
        }
    }

    fn check(&self, text: &QString) -> QString {
        use ferrix_core::input::InputError;
        let value = match ferrix_core::input::parse(&text.to_string()) {
            Ok(_) => return QString::default(),
            Err(InputError::UnknownCommand(name)) => {
                let typed = text.to_string();
                match bots::read_call(&self.offers(), typed.trim_start_matches('/').trim()) {
                    Ok(_) => return QString::default(),
                    Err(error) => bot_problem(&name, error),
                }
            }
            Err(InputError::SeveralLines) => serde_json::json!({ "why": "lines" }),
            Err(InputError::Incomplete(name)) => serde_json::json!({ "why": "incomplete", "name": name }),
        };
        QString::from(&value.to_string())
    }

    #[allow(clippy::unused_self)]
    fn read_link(&self, link: &QString) -> QString {
        let place = crate::link::read(&link.to_string());
        QString::from(&serde_json::json!(place).to_string())
    }

    #[allow(clippy::unused_self)]
    fn recovery_code(&self) -> QString {
        let code = ferrix_core::passkey::recovery_code();
        code.map(|code| QString::from(code.expose())).unwrap_or_default()
    }

    #[allow(clippy::unused_self)]
    fn draw_code(&self, text: &QString) -> QString {
        use base64::Engine as _;
        let code = ferrix_files::code::draw(&text.to_string());
        let address = code.map(|png| {
            format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
        });
        QString::from(address.as_deref().unwrap_or_default())
    }

    #[allow(clippy::unused_self)]
    fn starts_hidden(&self) -> bool {
        HIDDEN.get().copied().unwrap_or(false)
    }

    #[allow(clippy::unused_self)]
    fn touch(&self) -> bool {
        // The variable is for trying it on a computer.
        cfg!(any(target_os = "android", target_os = "ios")) || std::env::var_os("FERRIX_TOUCH").is_some()
    }

    #[allow(clippy::unused_self)]
    fn buzz(&self) {
        crate::system::ask("buzz", &serde_json::json!({}));
    }

    #[allow(clippy::unused_self)]
    fn device(&self, what: &QString, json: &QString) -> QString {
        let with = serde_json::from_str(&json.to_string()).unwrap_or_default();
        QString::from(crate::system::ask(&what.to_string(), &with).as_deref().unwrap_or_default())
    }

    #[allow(clippy::unused_self)]
    fn autostart(&self) -> QString {
        let state = match crate::autostart::is_on() {
            _ if !crate::autostart::possible() => "no",
            true => "on",
            false => "off",
        };
        QString::from(state)
    }

    fn set_autostart(&self, on: bool) -> QString {
        if let Err(error) = crate::autostart::set(on) {
            tracing::error!("starting with the system: {error}");
        }
        self.autostart()
    }

    #[allow(clippy::unused_self)]
    fn use_language(&self, language: &QString) {
        qobject::show_language(language);
    }

    fn offers(&self) -> Vec<bots::Offer> {
        serde_json::from_str(&self.bots.to_string()).unwrap_or_default()
    }

    #[allow(clippy::unused_self)]
    fn check_field(&self, key: &QString, value: &QString) -> QString {
        let (key, value) = (key.to_string(), value.to_string());
        if key == "timezone" && !value.is_empty() && crate::clock::offset(&value).is_none() {
            return QString::from("timezone");
        }
        let why = Some(value).filter(|v| !v.is_empty()).and_then(|v| ferrix_core::check_field(&key, &v));
        QString::from(why.unwrap_or_default())
    }

    #[allow(clippy::unused_self)]
    fn time_zone(&self) -> QString {
        QString::from(&crate::clock::here().unwrap_or_default())
    }

    fn notify(&self, conversation: &QString, title: &QString, body: &QString, direct: bool) {
        let id = conversation.to_string();
        if cfg!(target_os = "android") {
            let it = serde_json::json!({
                "id": id, "title": title.to_string(), "body": body.to_string(), "direct": direct,
                "answer": true,
            });
            crate::system::ask("notify", &it);
            return;
        }
        let requests = self.requests.clone();
        let core = self.qt_thread();
        let chosen = {
            let id = id.clone();
            move |token: String| {
                let open = serde_json::from_value(serde_json::json!({ "do": "open", "id": id }));
                if let (Some(requests), Ok(open)) = (requests, open) {
                    let _ = requests.send(open);
                }
                let raise = serde_json::json!({ "what": "raise", "token": token }).to_string();
                let _ = core.queue(move |core| core.happened(QString::from(&raise)));
            }
        };
        crate::notify::show(id, title.to_string(), &body.to_string(), chosen);
    }

    fn commands(&self, start: &QString) -> QString {
        let start = start.to_string().to_lowercase();
        let found = ferrix_core::input::COMMANDS.iter().filter(|(name, _)| name.starts_with(&start));
        let mut found: Vec<_> =
            found.map(|(name, usage)| serde_json::json!({ "name": name, "usage": usage })).collect();
        for offer in self.offers().iter().filter(|o| o.written.to_lowercase().starts_with(&start)) {
            let options = offer.command.options.iter().map(|option| {
                let name = &option.name;
                if option.required { format!("<{name}>") } else { format!("[{name}]") }
            });
            found.push(serde_json::json!({
                "name": offer.written,
                "usage": options.collect::<Vec<_>>().join(" "),
                "bot": offer.bot,
                "about": offer.command.description,
                "options": offer.command.options,
                "private": offer.context == bots::Context::Private,
            }));
        }
        QString::from(&serde_json::Value::from(found).to_string())
    }
}

/// What is wrong with a command of a bot.
fn bot_problem(name: &str, error: bots::CallError) -> serde_json::Value {
    use bots::CallError;
    use serde_json::json;
    let about = |why: &str, option: &str, detail: &str| json!({ "why": why, "name": name, "option": option, "detail": detail });
    match error {
        CallError::Unknown => about("unknown", "", ""),
        CallError::SayWhich(names) => about("which", "", &names.join(", ")),
        CallError::Missing(option) => about("missing", &option, ""),
        CallError::TooMany(value) => about("too-many", "", &value),
        CallError::NotAChoice { option, choices } => about("choice", &option, &choices),
        CallError::NotANumber(option) => about("number", &option, ""),
        CallError::NotYesOrNo(option) => about("yes-no", &option, ""),
        CallError::NotAChannel(option) => about("channel", &option, ""),
        CallError::TooLong => about("too-long", "", ""),
    }
}

#[derive(Default)]
pub struct RowModelRust {
    rows: Vec<Row>,
}

/// Positions in a list fit easily: it has a few thousand rows.
fn position(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

impl qobject::RowModel {
    fn attach(self: Pin<&mut Self>, list: &QString) {
        let list = match list.to_string().as_str() {
            "networks" => List::Networks,
            "conversations" => List::Conversations,
            "messages" => List::Messages,
            "members" => List::Members,
            "hits" => List::Hits,
            "marks" => List::Marks,
            other => {
                tracing::error!("there is no list {other}");
                return;
            }
        };
        MODELS.lock().unwrap_or_else(PoisonError::into_inner).push((list, self.qt_thread()));
    }

    fn find(&self, key: &QString) -> i32 {
        let key = key.to_string();
        self.rows.iter().position(|row| row.key == key).map_or(-1, position)
    }

    fn get(&self, row: i32) -> QString {
        let row = usize::try_from(row).ok().and_then(|row| self.rows.get(row));
        row.map_or_else(QString::default, |row| QString::from(&*row.json))
    }

    fn size(&self) -> i32 {
        position(self.rows.len())
    }

    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() { 0 } else { position(self.rows.len()) }
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        if role == JSON { QVariant::from(&self.get(index.row())) } else { QVariant::default() }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut names = QHash::default();
        names.insert(JSON, QByteArray::from("json"));
        names
    }

    fn step(mut self: Pin<&mut Self>, step: Step) {
        let none = QModelIndex::default();
        let (at, count) = match &step {
            Step::Reset(_) => {
                self.as_mut().begin_reset_model();
                self.as_mut().apply(step);
                self.end_reset_model();
                return;
            }
            Step::Remove { at, count } => (*at, *count),
            Step::Insert { at, rows } | Step::Change { at, rows } => (*at, rows.len()),
        };
        let (first, last) = (position(at), position(at + count - 1));
        match step {
            Step::Remove { .. } => {
                self.as_mut().begin_remove_rows(&none, first, last);
                self.as_mut().apply(step);
                self.end_remove_rows();
            }
            Step::Insert { .. } => {
                self.as_mut().begin_insert_rows(&none, first, last);
                self.as_mut().apply(step);
                self.end_insert_rows();
            }
            Step::Change { .. } | Step::Reset(_) => {
                self.as_mut().apply(step);
                let (first, last) = (self.index(first, 0, &none), self.index(last, 0, &none));
                self.data_changed(&first, &last, &QList::default());
            }
        }
    }

    fn apply(self: Pin<&mut Self>, step: Step) {
        apply(&mut self.rust_mut().get_mut().rows, step);
    }
}

/// Carries everything over to the thread of Qt, in the same order.
struct QtScreen {
    core: CxxQtThread<qobject::Core>,
    models: Vec<(List, CxxQtThread<qobject::RowModel>)>,
}

impl Screen for QtScreen {
    fn list(&mut self, list: List, steps: Vec<Step>) {
        let Some((_, model)) = self.models.iter().find(|(name, _)| *name == list) else { return };
        // It fails only when the window is gone.
        let _ = model.queue(move |mut model| {
            for step in steps {
                model.as_mut().step(step);
            }
        });
    }

    fn part(&mut self, part: Part, json: String) {
        let _ = self.core.queue(move |core| {
            let json = QString::from(&json);
            match part {
                Part::Overview => core.set_overview(json),
                Part::Current => core.set_current(json),
                Part::Everywhere => core.set_everywhere(json),
                Part::Settings => core.set_settings(json),
                Part::Bots => core.set_bots(json),
                Part::Uploads => core.set_uploads(json),
                Part::Calls => core.set_calls(json),
            }
        });
    }

    fn event(&mut self, json: String) {
        let _ = self.core.queue(move |core| core.happened(QString::from(&json)));
    }

    fn pictures(&self) -> crate::studio::Show {
        Box::new(|name, picture| match picture {
            Some(it) => qobject::show_picture(&name, it.width, it.height, &it.rgbx),
            None => qobject::show_picture(&name, 0, 0, &[]),
        })
    }

    fn system(&self, what: &str, with: &serde_json::Value) -> Option<String> {
        crate::system::ask(what, with)
    }

    fn camera(&self) -> Option<(u32, u32, Vec<u8>)> {
        let (mut width, mut height) = (0, 0);
        let pixels = qobject::copy_picture("me/camera", &mut width, &mut height);
        (!pixels.is_empty()).then_some((width, height, pixels))
    }
}
