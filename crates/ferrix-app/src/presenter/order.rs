//! The list of conversations as the person arranged it.

use ferrix_core::{BufferKind, BufferView};
use serde_json::{Value, json};

use crate::rows::Row;

/// The parts of the list, in their order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    Server,
    Favorites,
    /// The name in lower case comes first, for the order.
    Folder(String, String),
    Channels,
    Direct,
    Archive,
}

impl Group {
    pub(super) fn of(buffer: &BufferView) -> Self {
        let place = &buffer.place;
        match buffer.kind {
            BufferKind::Server => Self::Server,
            _ if place.archived => Self::Archive,
            _ if place.favorite => Self::Favorites,
            _ if !place.folder.is_empty() => Self::Folder(place.folder.to_lowercase(), place.folder.clone()),
            BufferKind::Channel => Self::Channels,
            BufferKind::Direct => Self::Direct,
        }
    }

    /// Names it among all others.
    pub(super) fn key(&self) -> String {
        match self {
            Self::Folder(_, name) => format!("folder:{name}"),
            _ => self.kind().to_owned(),
        }
    }

    const fn kind(&self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Favorites => "favorites",
            Self::Folder(..) => "folder",
            Self::Channels => "channels",
            Self::Direct => "direct",
            Self::Archive => "archive",
        }
    }

    /// The line above the group.
    pub(super) fn head(&self, members: &[&BufferView], closed: bool) -> Row {
        let name = if let Self::Folder(_, name) = self { name } else { "" };
        let calls = || members.iter().filter(|buffer| !buffer.muted);
        let value: Value = json!({
            "head": self.kind(),
            "key": self.key(),
            "name": name,
            "closed": closed,
            "unread": calls().map(|buffer| buffer.unread).sum::<usize>(),
            "mentions": calls().map(|buffer| buffer.mentions).sum::<usize>(),
        });
        Row::new(format!("head {}", self.key()), &value)
    }
}

/// The conversations of a network in their groups.
pub(super) fn grouped(buffers: &[BufferView], network: Option<i64>) -> Vec<(Group, Vec<&BufferView>)> {
    let mut all: Vec<(Group, &BufferView)> = buffers
        .iter()
        .filter(|buffer| Some(buffer.id.network) == network)
        .map(|buffer| (Group::of(buffer), buffer))
        .collect();
    // They are sorted by kind and name, and stay so within a group.
    all.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut groups: Vec<(Group, Vec<&BufferView>)> = Vec::new();
    for (group, buffer) in all {
        match groups.last_mut() {
            Some((last, members)) if *last == group => members.push(buffer),
            _ => groups.push((group, vec![buffer])),
        }
    }
    groups
}
