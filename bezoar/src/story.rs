//! From the logs to a graded list of what the source led to.

use crate::command::Deed;
use crate::log::Logs;
use crate::source::{How, Source};
use bytes::Index;
use plan::Grade;
use std::collections::HashSet;
use trace::{Cause, Event};

#[derive(Clone, PartialEq)]
pub enum What {
    /// The step's edit with this number.
    File(usize),
    Deed(Deed, String),
}

/// One thing that a step did, as the user sees it.
pub struct Item {
    pub step: usize,
    pub what: What,
    pub grade: Grade,
    /// The fragment that the item shares with the source.
    pub proof: Option<String>,
}

pub struct Story {
    /// Why the source reached each step, if it did.
    pub causes: Vec<Option<Cause>>,
    /// The steps that took in the source itself.
    pub entries: Vec<(usize, How)>,
    /// All reached items, in time order. The user's number for one is its position plus 1.
    pub items: Vec<Item>,
    pub unrelated_edits: usize,
    pub unrelated_deeds: usize,
    /// The source's own text, as far as the logs hold it.
    pub text: Index,
    /// Whether there was more of it than `MAX_TEXT`.
    pub is_cut: bool,
}

/// No more of a source's text is compared once this much has been, which keeps the time in bounds.
const MAX_TEXT: usize = 4_000_000;

pub fn tell(logs: &Logs, source: &Source, extra: &str) -> Story {
    let mut events: Vec<Event> = Vec::new();
    let mut entries = Vec::new();
    let mut text = extra.to_string();
    let mut parts: HashSet<String> = HashSet::new();
    let mut is_cut = false;
    for (n, step) in logs.steps.iter().enumerate() {
        let how = source.taken_in(step);
        if let Some(how) = how {
            entries.push((n, how));
            let part = source.text_of(step, how);
            if parts.contains(&part) {
                // The same page, fetched again.
            } else if text.len() < MAX_TEXT {
                text.push_str(&part);
                text.push('\n');
                parts.insert(part);
            } else {
                is_cut = true;
            }
        }
        let reads: Vec<Vec<u8>> = step.reads.iter().map(|name| name.as_bytes().to_vec()).collect();
        let mut writes: Vec<Vec<u8>> = step.edits.iter().map(|edit| edit.path.as_bytes().to_vec()).collect();
        writes.extend(step.hands_over.iter().map(|name| name.as_bytes().to_vec()));
        events.push(Event { session: step.session, direct: how.is_some(), reads, writes });
    }
    let causes = trace::explain(&events);
    let text = Index::new(text.into_bytes());

    let mut items = Vec::new();
    let mut unrelated_edits = 0;
    let mut unrelated_deeds = 0;
    for (n, step) in logs.steps.iter().enumerate() {
        let mut found: Vec<(What, &str)> = Vec::new();
        for (e, edit) in step.edits.iter().enumerate() {
            found.push((What::File(e), edit.added.as_str()));
        }
        if let Some(reading) = &step.command {
            for (deed, shown) in &reading.deeds {
                found.push((What::Deed(*deed, shown.clone()), shown.as_str()));
            }
        }
        if step.outside {
            found.push((What::Deed(Deed::Outside, format!("{} {}", step.tool, step.asked.trim())), step.asked.as_str()));
        }
        for (what, added) in found {
            let added = added.trim();
            let (grade, place) = plan::judge(causes[n], added.as_bytes(), &text);
            if matches!(grade, Grade::Unrelated) {
                match what {
                    What::File(_) => unrelated_edits += 1,
                    What::Deed(..) => unrelated_deeds += 1,
                }
                continue;
            }
            let proof = place.map(|(i, j)| whole_match(added.as_bytes(), text.text(), i, j));
            items.push(Item { step: n, what, grade, proof });
        }
    }
    Story { causes, entries, items, unrelated_edits, unrelated_deeds, text, is_cut }
}

/// The longest text around the shared fragment that both hold, for the screen.
fn whole_match(a: &[u8], b: &[u8], i: usize, j: usize) -> String {
    let mut before = 0;
    while before < i && before < j && a[i - 1 - before] == b[j - 1 - before] {
        before += 1;
    }
    let mut after = 0;
    while i + after < a.len() && j + after < b.len() && a[i + after] == b[j + after] {
        after += 1;
    }
    String::from_utf8_lossy(&a[i - before..i + after]).into_owned()
}

impl Story {
    /// In words, how the source got to a step.
    pub fn because(&self, logs: &Logs, step: usize) -> String {
        match self.causes[step] {
            None => String::new(),
            Some(Cause::Source) => "this step took in the source itself".to_string(),
            Some(Cause::Through(from, place)) => format!("this step read {}", handed_over(logs, from, step, place)),
            Some(Cause::Session(first)) => {
                let how = match self.causes[first] {
                    Some(Cause::Through(from, place)) => format!("had read {}", handed_over(logs, from, first, place)),
                    _ => "had taken in the source".to_string(),
                };
                let mut text = format!("session {} {how}", short_id(logs, step));
                if logs.sessions[logs.steps[step].session].summarized {
                    text.push_str(". That session was summarized, so the link may be weaker than it looks");
                }
                text
            }
        }
    }
}

/// What step `to` read at `place` in its list, and whose step `from` had written it.
fn handed_over(logs: &Logs, from: usize, to: usize, place: usize) -> String {
    let name = crate::paths::short(&logs.steps[to].reads[place], &logs.home);
    if name.starts_with("answer of ") || name.starts_with("prompt of ") {
        return format!("the {} of subagent {}", &name[..6], &name[10..]);
    }
    format!("{name}, which session {} had changed", short_id(logs, from))
}

pub fn short_id(logs: &Logs, step: usize) -> String {
    logs.sessions[logs.steps[step].session].id.chars().take(8).collect()
}
