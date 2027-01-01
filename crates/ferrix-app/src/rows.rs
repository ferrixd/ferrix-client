//! The rows of a list, and how to get from one state of it to the next.
//!
//! Qt is told only what really changed, so that the list does not jump and
//! nothing loses its place.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A row: what it is, and what it shows, as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) key: String,
    pub(crate) json: Arc<str>,
}

impl Row {
    pub(crate) fn new(key: impl Into<String>, value: &serde_json::Value) -> Self {
        Self { key: key.into(), json: value.to_string().into() }
    }
}

/// One step. The positions are those after the steps before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Reset(Vec<Row>),
    Remove { at: usize, count: usize },
    Insert { at: usize, rows: Vec<Row> },
    Change { at: usize, rows: Vec<Row> },
}

/// The steps from `old` to `new`. Each key may occur once in a list.
pub(crate) fn steps(old: &[Row], new: &[Row]) -> Vec<Step> {
    let positions: HashMap<&str, usize> =
        new.iter().enumerate().map(|(at, row)| (row.key.as_str(), at)).collect();
    // The rows that stay: those that are in the same order in both lists. One
    // that has moved is removed and inserted again.
    let mut stay = HashSet::new();
    let mut last = None;
    for row in old {
        if let Some(&at) = positions.get(row.key.as_str())
            && last.is_none_or(|last| at > last)
        {
            last = Some(at);
            stay.insert(row.key.as_str());
        }
    }
    if stay.is_empty() {
        return if old.is_empty() && new.is_empty() { Vec::new() } else { vec![Step::Reset(new.to_vec())] };
    }

    let mut steps = Vec::new();
    // From the end, so that earlier positions stay valid.
    let mut end = old.len();
    while end > 0 {
        let gone = old[..end].iter().rev().take_while(|row| !stay.contains(row.key.as_str())).count();
        if gone > 0 {
            steps.push(Step::Remove { at: end - gone, count: gone });
            end -= gone;
        } else {
            end -= 1;
        }
    }
    let mut kept = old.iter().filter(|row| stay.contains(row.key.as_str()));
    let mut at = 0;
    while at < new.len() {
        let is_new = |row: &&Row| !stay.contains(row.key.as_str());
        let count = new[at..].iter().take_while(is_new).count();
        if count > 0 {
            steps.push(Step::Insert { at, rows: new[at..at + count].to_vec() });
            at += count;
            continue;
        }
        if kept.next().is_some_and(|before| before.json != new[at].json) {
            match steps.last_mut() {
                Some(Step::Change { at: from, rows }) if *from + rows.len() == at => {
                    rows.push(new[at].clone());
                }
                _ => steps.push(Step::Change { at, rows: vec![new[at].clone()] }),
            }
        }
        at += 1;
    }
    steps
}

/// Does one step.
pub(crate) fn apply(list: &mut Vec<Row>, step: Step) {
    match step {
        Step::Reset(rows) => *list = rows,
        Step::Remove { at, count } => drop(list.drain(at..at + count)),
        Step::Insert { at, rows } => drop(list.splice(at..at, rows)),
        Step::Change { at, rows } => drop(list.splice(at..at + rows.len(), rows)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Row> {
        // An upper case letter is the same row with another content.
        text.chars().map(|c| Row { key: c.to_lowercase().to_string(), json: c.to_string().into() }).collect()
    }

    #[test]
    fn only_differences_are_told() {
        assert_eq!(steps(&rows("abc"), &rows("abc")), []);
        assert_eq!(steps(&rows("ab"), &rows("abc")), [Step::Insert { at: 2, rows: rows("c") }]);
        assert_eq!(steps(&rows("abcde"), &rows("ade")), [Step::Remove { at: 1, count: 2 }]);
        assert_eq!(steps(&rows("abcd"), &rows("aBCd")), [Step::Change { at: 1, rows: rows("BC") }]);
        assert_eq!(steps(&rows("ab"), &rows("xy")), [Step::Reset(rows("xy"))]);
        assert_eq!(steps(&rows("ab"), &[]), [Step::Reset(vec![])]);
    }

    #[test]
    fn the_steps_lead_to_the_new_list() {
        // All lists of up to four of five letters, in two contents.
        let mut lists = vec![String::new()];
        for from in 0.. {
            let Some(list) = lists.get(from).cloned() else { break };
            if list.len() < 4 {
                let unused =
                    "abcdB".chars().filter(|c| !list.to_lowercase().contains(c.to_ascii_lowercase()));
                lists.extend(unused.map(|c| format!("{list}{c}")));
            }
        }
        for old in &lists {
            for new in &lists {
                let (mut list, new_rows) = (rows(old), rows(new));
                for step in steps(&list.clone(), &new_rows) {
                    apply(&mut list, step);
                }
                assert_eq!(list, new_rows, "{old} → {new}");
            }
        }
    }
}
