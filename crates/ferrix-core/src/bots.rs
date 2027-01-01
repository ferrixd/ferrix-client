//! The commands of bots (`draft/bot-cmds`) and the steps of their work
//! (`draft/bot-tools`).
//!
//! What a bot says about itself is text from a stranger: it is checked and cut
//! to size here, and only ever shown as text.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use ferrix_irc::format;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MAX_COMMANDS: usize = 64;
const MAX_OPTIONS: usize = 16;
const MAX_CHOICES: usize = 64;
const MAX_LIST: usize = 64 * 1024;
const MAX_TEXT: usize = 200;
const MAX_STEPS: usize = 100;
const MAX_CONTENT: usize = 20_000;

/// Names people type secrets after. A command of a bot with such a name is
/// only reached by naming the bot, too.
const DELICATE: &[&str] = &[
    "oper", "pass", "password", "login", "logon", "identify", "auth", "register", "nickserv", "ns",
    "chanserv", "cs", "ghost", "recover", "sasl", "quit", "connect", "server",
];

/// Where a command can be called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Context {
    /// In a channel, for all to see.
    Public,
    /// In a channel, between the person and the bot.
    Private,
    /// In a conversation with the bot.
    Pm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    String,
    Int,
    Bool,
    User,
    Channel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotOption {
    pub name: String,
    pub kind: OptionKind,
    pub required: bool,
    pub description: String,
    pub choices: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCommand {
    pub name: String,
    pub description: String,
    pub contexts: Vec<Context>,
    pub options: Vec<BotOption>,
}

/// A bot and its commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bot {
    pub(crate) nick: String,
    pub(crate) commands: Vec<BotCommand>,
}

/// A command that can be used in a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub bot: String,
    /// How it is written: with the name of the bot where the plain name is not
    /// clear or not safe.
    pub written: String,
    pub context: Context,
    pub command: BotCommand,
}

/// Why a command of a bot cannot be called like this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// No bot here has it.
    Unknown,
    /// Several bots have it.
    SayWhich(Vec<String>),
    Missing(String),
    TooMany(String),
    NotAChoice {
        option: String,
        choices: String,
    },
    NotANumber(String),
    NotYesOrNo(String),
    NotAChannel(String),
    TooLong,
}

/// A command with its values, ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub bot: String,
    pub context: Context,
    pub name: String,
    pub options: Map<String, Value>,
}

/// One line of plain text, cut to size.
fn plain(value: Option<&Value>) -> String {
    let text = value.and_then(Value::as_str).unwrap_or_default();
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format::clean(&spaced).trim().chars().take(MAX_TEXT).collect()
}

fn is_name(name: &str) -> bool {
    (1..=32).contains(&name.chars().count())
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

/// The JSON object in the value of a tag.
pub(crate) fn decode(value: &str) -> Option<Map<String, Value>> {
    if value.is_empty() || value.len() > MAX_LIST {
        return None;
    }
    let bytes = STANDARD.decode(value).or_else(|_| STANDARD_NO_PAD.decode(value)).ok()?;
    match serde_json::from_slice(&bytes).ok()? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

pub(crate) fn encode(value: &Value) -> String {
    STANDARD.encode(value.to_string())
}

fn fits(kind: OptionKind, value: &Value) -> bool {
    match kind {
        OptionKind::Int => value.is_i64(),
        OptionKind::Bool => value.is_boolean(),
        OptionKind::String => value.is_string(),
        OptionKind::User | OptionKind::Channel => value.as_str().is_some_and(|text| {
            !text.is_empty()
                && text.len() <= 64
                && !text.starts_with(':')
                && !text.contains(|c: char| c.is_whitespace() || c == ',')
                && text.starts_with(['#', '&']) == (kind == OptionKind::Channel)
        }),
    }
}

fn read_option(value: &Value) -> Option<BotOption> {
    let name = value.get("name")?.as_str().filter(|name| is_name(name))?;
    let kind = OptionKind::deserialize(value.get("type")?).ok()?;
    let choices: &[Value] = value.get("choices").and_then(Value::as_array).map_or(&[], Vec::as_slice);
    // Without those that do not fit, others would be allowed that are not.
    if choices.len() > MAX_CHOICES || !choices.iter().all(|choice| fits(kind, choice)) {
        return None;
    }
    Some(BotOption {
        name: name.to_owned(),
        kind,
        required: value.get("required") == Some(&Value::Bool(true)),
        description: plain(value.get("description")),
        choices: choices.to_vec(),
    })
}

/// The commands in a list. One that is not described properly is left out: it
/// could not be called properly.
pub(crate) fn read_commands(list: &Map<String, Value>) -> Option<Vec<BotCommand>> {
    let mut commands: Vec<BotCommand> = Vec::new();
    for item in list.get("commands")?.as_array()?.iter().take(MAX_COMMANDS) {
        let Some(name) = item.get("name").and_then(Value::as_str).filter(|name| is_name(name)) else {
            continue;
        };
        let name = name.to_lowercase();
        let given: &[Value] = item.get("options").and_then(Value::as_array).map_or(&[], Vec::as_slice);
        let options: Option<Vec<_>> = given.iter().map(read_option).collect();
        let contexts: Vec<Context> = item
            .get("contexts")
            .and_then(Value::as_array)
            .map(|all| all.iter().take(3).filter_map(|c| Context::deserialize(c).ok()).collect())
            .unwrap_or_default();
        let Some(options) = options.filter(|options| options.len() <= MAX_OPTIONS) else { continue };
        if !contexts.is_empty() && commands.iter().all(|c| c.name != name) {
            commands.push(BotCommand {
                name,
                description: plain(item.get("description")),
                contexts,
                options,
            });
        }
    }
    Some(commands)
}

/// How a command is called in a place: for all to see if it can be.
fn context(command: &BotCommand, channel: bool) -> Option<Context> {
    let possible: &[Context] = if channel { &[Context::Public, Context::Private] } else { &[Context::Pm] };
    possible.iter().copied().find(|context| command.contexts.contains(context))
}

/// What the bots in a conversation offer.
pub(crate) fn offers<'a>(bots: impl Iterator<Item = &'a Bot>, channel: bool) -> Vec<Offer> {
    let here: Vec<(&Bot, &BotCommand, Context)> = bots
        .flat_map(|bot| bot.commands.iter().map(move |command| (bot, command)))
        .filter_map(|(bot, command)| Some((bot, command, context(command, channel)?)))
        .collect();
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, command, _) in &here {
        *count.entry(&command.name).or_default() += 1;
    }
    let mut offers: Vec<Offer> = here
        .iter()
        .map(|(bot, command, context)| {
            let clear = count.get(command.name.as_str()) == Some(&1)
                && !crate::input::is_command(&command.name)
                && !DELICATE.contains(&command.name.as_str());
            let name = &command.name;
            Offer {
                bot: bot.nick.clone(),
                written: if clear { name.clone() } else { format!("{name}@{}", bot.nick) },
                context: *context,
                command: (*command).clone(),
            }
        })
        .collect();
    offers.sort_by(|a, b| a.written.cmp(&b.written));
    offers
}

/// Reads what was typed after the slash.
///
/// # Errors
///
/// No bot here has this command, or the values do not fit.
pub fn read_call(offers: &[Offer], typed: &str) -> Result<Call, CallError> {
    let (verb, text) = typed.split_once(char::is_whitespace).unwrap_or((typed, ""));
    let same = |a: &str| a.to_lowercase() == verb.to_lowercase();
    let offer = offers
        .iter()
        .find(|offer| same(&offer.written) || same(&format!("{}@{}", offer.command.name, offer.bot)));
    let Some(offer) = offer else {
        let several: Vec<_> =
            offers.iter().filter(|o| same(&o.command.name)).map(|o| format!("/{}", o.written)).collect();
        return Err(if several.is_empty() { CallError::Unknown } else { CallError::SayWhich(several) });
    };
    let call = Call {
        bot: offer.bot.clone(),
        context: offer.context,
        name: offer.command.name.clone(),
        options: read_values(&offer.command, text)?,
    };
    // What fits into the tags of a message.
    if Value::Object(call.options.clone()).to_string().len() > 2800 {
        return Err(CallError::TooLong);
    }
    Ok(call)
}

/// Words, with quotes around those that have spaces: `name:"two words"`.
fn words(text: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let word = rest.split(char::is_whitespace).next().unwrap_or(rest);
        let name = word
            .split_once(':')
            .filter(|(name, _)| !name.is_empty() && is_name(name) && rest.len() > name.len() + 1)
            .filter(|(name, _)| !rest[name.len() + 1..].starts_with(char::is_whitespace))
            .map(|(name, _)| name.to_owned());
        let value = &rest[name.as_ref().map_or(0, |name| name.len() + 1)..];
        let (value, after) = match value.strip_prefix('"').and_then(|quoted| quoted.split_once('"')) {
            Some((quoted, after)) => (quoted, after),
            None => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        out.push((name, value.to_owned()));
        rest = after.trim_start();
    }
    out
}

/// `city:Berlin days:2`, or the values alone in their order.
fn read_values(command: &BotCommand, text: &str) -> Result<Map<String, Value>, CallError> {
    let mut given: BTreeMap<&str, String> = BTreeMap::new();
    let mut loose = Vec::new();
    for (name, value) in words(text) {
        match name.as_deref().and_then(|name| command.options.iter().find(|o| o.name == name)) {
            Some(option) => {
                given.insert(&option.name, value);
            }
            None => loose.push(name.map_or_else(|| value.clone(), |name| format!("{name}:{value}"))),
        }
    }
    let open: Vec<&BotOption> =
        command.options.iter().filter(|o| !given.contains_key(o.name.as_str())).collect();
    for (at, value) in loose.into_iter().enumerate() {
        let option = open.get(at).or(open.last()).copied();
        let Some(option) = option.filter(|o| at < open.len() || o.kind == OptionKind::String) else {
            return Err(CallError::TooMany(value));
        };
        given
            .entry(&option.name)
            .and_modify(|before| {
                before.push(' ');
                before.push_str(&value);
            })
            .or_insert_with(|| value.clone());
    }
    let mut options = Map::new();
    for option in &command.options {
        match given.get(option.name.as_str()) {
            Some(text) => {
                options.insert(option.name.clone(), read_value(option, text)?);
            }
            None if option.required => return Err(CallError::Missing(option.name.clone())),
            None => {}
        }
    }
    Ok(options)
}

fn as_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn read_value(option: &BotOption, text: &str) -> Result<Value, CallError> {
    let name = || option.name.clone();
    if !option.choices.is_empty() {
        let choice = option.choices.iter().find(|c| as_text(c).to_lowercase() == text.to_lowercase());
        return choice.cloned().ok_or_else(|| CallError::NotAChoice {
            option: name(),
            choices: option.choices.iter().map(as_text).collect::<Vec<_>>().join(", "),
        });
    }
    match option.kind {
        OptionKind::Int => {
            let number = text.parse::<i64>().ok().filter(|n| n.unsigned_abs() < 1 << 53);
            number.map(Value::from).ok_or_else(|| CallError::NotANumber(name()))
        }
        OptionKind::Bool => match text.to_lowercase().as_str() {
            "true" | "yes" | "on" | "1" | "ja" | "an" => Ok(Value::Bool(true)),
            "false" | "no" | "off" | "0" | "nein" | "aus" => Ok(Value::Bool(false)),
            _ => Err(CallError::NotYesOrNo(name())),
        },
        OptionKind::User => Ok(Value::from(text.trim_start_matches('@'))),
        OptionKind::Channel if text.starts_with(['#', '&']) => Ok(Value::from(text)),
        OptionKind::Channel => Err(CallError::NotAChannel(name())),
        OptionKind::String => Ok(Value::from(text)),
    }
}

/// A call as its caller would type it, and the channel it is about.
pub(crate) fn describe_call(value: &str) -> Option<(String, Option<String>)> {
    let raw = decode(value)?;
    let name = raw.get("name")?.as_str().filter(|name| is_name(name))?;
    let mut text = format!("/{name}");
    for (key, value) in raw.get("options").and_then(Value::as_object).into_iter().flatten().take(MAX_OPTIONS)
    {
        if value.is_string() || value.is_number() || value.is_boolean() {
            let (key, value) = (plain(Some(&json!(key))), plain(Some(&json!(as_text(value)))));
            let quote = if value.is_empty() || value.contains(char::is_whitespace) { "\"" } else { "" };
            text.push_str(&format!(" {key}:{quote}{value}{quote}"));
        }
    }
    Some((text, raw.get("channel").and_then(Value::as_str).map(str::to_owned)))
}

// --- steps ---

/// One step of a bot at work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: String,
    /// `reasoning`, `tool-call`, `tool-result` or `text`.
    pub kind: String,
    /// `start`, `running`, `pending-approval`, `complete`, `failed` or
    /// `cancelled`.
    pub state: String,
    pub tool: String,
    pub label: String,
    pub content: String,
    pub truncated: bool,
    pub by: String,
}

/// What a bot does before it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Workflow {
    pub key: u64,
    pub id: String,
    pub nick: String,
    /// The message that started it.
    pub trigger: String,
    pub name: String,
    /// `start`, `reasoning`, `running`, `complete`, `failed`, `cancelled`, or
    /// `silent` if the bot says nothing any more.
    pub state: String,
    pub interactive: bool,
    pub steps: Vec<Step>,
    pub by: String,
    #[serde(skip)]
    pub(crate) place: String,
    #[serde(skip)]
    pub(crate) heard: i64,
}

impl Workflow {
    /// Whether nothing more is to come.
    #[must_use]
    pub fn is_over(&self) -> bool {
        matches!(self.state.as_str(), "complete" | "failed" | "cancelled" | "silent")
    }
}

fn one_of(value: Option<&Value>, known: &[&str]) -> Option<String> {
    value.and_then(Value::as_str).filter(|value| known.contains(value)).map(str::to_owned)
}

fn id(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).filter(|id| (1..=200).contains(&id.len())).map(str::to_owned)
}

/// What one message says about a workflow.
pub(crate) enum News {
    Workflow { id: String, state: String, name: String, trigger: String, interactive: bool, by: String },
    Step { workflow: String, raw: Map<String, Value> },
}

pub(crate) fn read_news(value: &str) -> Option<News> {
    let raw = decode(value)?;
    match raw.get("msg")?.as_str()? {
        "workflow" => Some(News::Workflow {
            id: id(raw.get("id"))?,
            state: one_of(
                raw.get("state"),
                &["start", "reasoning", "running", "complete", "failed", "cancelled"],
            )?,
            name: plain(raw.get("name")),
            trigger: id(raw.get("trigger")).unwrap_or_default(),
            interactive: raw
                .get("features")
                .and_then(Value::as_array)
                .is_some_and(|all| all.iter().take(10).any(|f| f == "interactive")),
            by: plain(raw.get("cancelled-by")),
        }),
        "step" => Some(News::Step { workflow: id(raw.get("wid"))?, raw }),
        _ => None,
    }
}

/// Takes over what a bot says about a step.
pub(crate) fn apply_step(workflow: &mut Workflow, raw: &Map<String, Value>) {
    let states = ["start", "running", "pending-approval", "complete", "failed", "cancelled"];
    let Some(sid) = id(raw.get("sid")) else { return };
    let Some(state) = one_of(raw.get("state"), &states) else { return };
    let kinds = ["reasoning", "tool-call", "tool-result", "text"];
    let Some(kind) = one_of(raw.get("type"), &kinds) else { return };
    let at = workflow.steps.iter().position(|step| step.id == sid).unwrap_or_else(|| {
        workflow.steps.push(Step {
            id: sid,
            kind: String::new(),
            state: String::new(),
            tool: String::new(),
            label: String::new(),
            content: String::new(),
            truncated: false,
            by: String::new(),
        });
        workflow.steps.len() - 1
    });
    if at >= MAX_STEPS {
        workflow.steps.truncate(MAX_STEPS);
        return;
    }
    let step = &mut workflow.steps[at];
    (step.state, step.kind) = (state, kind);
    for (field, name) in
        [(&mut step.tool, "tool"), (&mut step.label, "label"), (&mut step.by, "cancelled-by")]
    {
        let text = plain(raw.get(name));
        if !text.is_empty() {
            *field = text;
        }
    }
    match raw.get("content") {
        // A text goes on where it was; the input of a tool is a whole.
        Some(Value::String(more)) => step.content.push_str(&format::clean(more)),
        None | Some(Value::Null) => {}
        Some(value) => step.content = format::clean(&serde_json::to_string_pretty(value).unwrap_or_default()),
    }
    step.truncated |= raw.get("truncated") == Some(&Value::Bool(true));
    if step.content.len() > MAX_CONTENT {
        step.content.truncate(step.content.floor_char_boundary(MAX_CONTENT));
        step.truncated = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weather() -> Vec<Offer> {
        let list = json!({ "commands": [
            { "name": "Weather", "description": "How it will be\u{202e}", "contexts": ["public", "pm"], "options": [
                { "name": "city", "type": "string", "required": true },
                { "name": "days", "type": "int" },
                { "name": "unit", "type": "string", "choices": ["C", "F"] } ] },
            { "name": "login", "contexts": ["private"] },
            { "name": "broken", "contexts": ["public"], "options": [{ "name": "x", "type": "nothing" }] },
            { "name": "bad name", "contexts": ["public"] },
        ] });
        let commands = read_commands(list.as_object().unwrap()).unwrap();
        offers([Bot { nick: "helper".into(), commands }].iter(), true)
    }

    #[test]
    fn only_proper_commands_are_offered() {
        let written: Vec<_> = weather().into_iter().map(|offer| offer.written).collect();
        assert_eq!(written, ["login@helper", "weather"], "a secret is not typed after it by mistake");
    }

    #[test]
    fn values_are_read_and_checked() {
        let offers = weather();
        let call = |text: &str| read_call(&offers, text).map(|call| Value::Object(call.options).to_string());
        assert_eq!(call("weather Berlin 2 f").unwrap(), r#"{"city":"Berlin","days":2,"unit":"F"}"#);
        assert_eq!(call("WEATHER days:3 city:\"Bad Ems\"").unwrap(), r#"{"city":"Bad Ems","days":3}"#);
        assert_eq!(call("weather@helper a:b").unwrap(), r#"{"city":"a:b"}"#);
        assert_eq!(call("weather"), Err(CallError::Missing("city".into())));
        assert_eq!(call("weather x days:many"), Err(CallError::NotANumber("days".into())));
        assert!(matches!(call("weather x 1 K"), Err(CallError::NotAChoice { .. })));
        assert_eq!(call("login"), Err(CallError::SayWhich(vec!["/login@helper".into()])));
        assert_eq!(call("nothing"), Err(CallError::Unknown));
        assert_eq!(call("weather \"").unwrap(), r#"{"city":"\""}"#);
    }

    #[test]
    fn calls_can_be_read_again() {
        let value = encode(&json!({ "name": "weather", "options": { "city": "Bad Ems", "days": 2 } }));
        assert_eq!(describe_call(&value).unwrap().0, "/weather city:\"Bad Ems\" days:2");
        assert_eq!(describe_call("%%%"), None);
    }
}
