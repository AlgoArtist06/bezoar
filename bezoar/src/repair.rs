//! The undo of files: plan, backup, writing, and putting it back.

use crate::log::Logs;
use crate::paths;
use crate::story::{Story, What};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use undo::{Change, Outcome, Side, Step};

pub struct FilePlan {
    pub path: String,
    pub now: Option<Vec<u8>>,
    pub then: Option<Vec<u8>>,
    /// The number of each chosen item, and what the undo could do for it.
    pub outcomes: Vec<(usize, Outcome)>,
    /// Why the file can't be changed at all.
    pub problem: Option<String>,
}

impl FilePlan {
    pub fn changes_something(&self) -> bool {
        self.problem.is_none() && self.now != self.then
    }
}

fn blank() -> Change {
    Change { chosen: false, before: Side::Unknown, after: Side::Unknown, ways: Vec::new() }
}

/// The file's bytes, nothing if it isn't there, or why it can't be handled.
fn look(path: &str) -> Result<Option<Vec<u8>>, String> {
    // A backup's list has one line for each file, and a line break in a name could forge one.
    if path.contains(|c: char| c.is_control()) {
        return Err("has a control character in its name".to_string());
    }
    let data = match fs::symlink_metadata(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("can't be read: {error}")),
    };
    if data.is_symlink() {
        return Err("is a link, and bezoar doesn't follow links".to_string());
    }
    if !data.is_file() {
        return Err("isn't an ordinary file".to_string());
    }
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) => Err(format!("can't be read: {error}")),
    }
}

/// Works out what each file would be without the chosen items. It takes the changes out of `logs`.
pub fn plan(logs: &mut Logs, story: &Story, chosen: &[bool]) -> Vec<FilePlan> {
    let mut wanted: BTreeMap<String, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (n, item) in story.items.iter().enumerate() {
        if let What::File(edit) = item.what {
            if chosen[n] {
                let path = logs.steps[item.step].edits[edit].path.clone();
                wanted.entry(path).or_default().push((item.step, edit, n));
            }
        }
    }
    let mut plans = Vec::new();
    for (path, picked) in wanted {
        let mut changes = Vec::new();
        let mut owners = Vec::new();
        for (s, step) in logs.steps.iter_mut().enumerate() {
            for (e, edit) in step.edits.iter_mut().enumerate() {
                if edit.path == path {
                    let owner = picked.iter().find(|(step, edit, _)| *step == s && *edit == e).map(|(_, _, n)| *n);
                    let mut change = std::mem::replace(&mut edit.change, blank());
                    change.chosen = owner.is_some();
                    changes.push(change);
                    owners.push(owner);
                }
            }
        }
        let (now, problem) = match look(&path) {
            Ok(now) => (now, None),
            Err(problem) => (None, Some(problem)),
        };
        let (then, outcomes) = undo::take_back_all(&changes, now.clone());
        let outcomes = owners
            .iter()
            .rev()
            .zip(outcomes)
            .filter_map(|(owner, outcome)| owner.map(|n| (n, if problem.is_some() { Outcome::Conflict } else { outcome })))
            .collect();
        plans.push(FilePlan { path, now, then, outcomes, problem });
    }
    plans
}

/// Days since 1970 as a date, by Howard Hinnant's method.
fn date(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let month_name = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + if month_name <= 2 { 1 } else { 0 };
    (year, month_name, rest - (153 * month + 2) / 5 + 1)
}

fn stamp() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|it| it.as_secs()).unwrap_or(0);
    let (year, month, day) = date(seconds / 86_400);
    let time = seconds % 86_400;
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", time / 3_600, time / 60 % 60, time % 60)
}

/// Only the user can read the new file, since it may hold a copy of a private one.
fn write_new(path: &str, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes the names in a folder last through a power cut. Some file systems don't allow this, and then it does nothing.
fn sync_folder(folder: &str) {
    if let Ok(folder) = fs::File::open(folder) {
        let _ = folder.sync_all();
    }
}

/// The mode that a file gets if nothing is known of an earlier one.
const USUAL_MODE: u32 = 0o644;

fn mode_of(path: &str) -> Option<u32> {
    fs::metadata(path).ok().map(|data| data.permissions().mode() & 0o7777)
}

/// Puts the bytes in the file's place in one step, so that a crash leaves either the old file or the new one.
/// A file that is there keeps its mode, and another one gets `mode`.
fn put(path: &str, bytes: Option<&[u8]>, mode: u32) -> io::Result<()> {
    let Some(bytes) = bytes else {
        fs::remove_file(path)?;
        sync_folder(paths::parent(path));
        return Ok(());
    };
    let beside = format!("{}/.{}.bezoar-new", paths::parent(path), paths::name(path));
    if fs::symlink_metadata(&beside).is_ok() {
        fs::remove_file(&beside)?;
    }
    write_new(&beside, bytes)?;
    fs::set_permissions(&beside, fs::Permissions::from_mode(mode_of(path).unwrap_or(mode)))?;
    fs::rename(&beside, path)?;
    sync_folder(paths::parent(path));
    Ok(())
}

fn state(bytes: &Option<Vec<u8>>) -> &'static str {
    if bytes.is_some() { "file" } else { "none" }
}

pub fn backups(home: &str) -> String {
    format!("{home}/.bezoar/backups")
}

pub struct Done {
    pub id: String,
    pub written: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// Saves every file first, and changes the files only when all copies are on the disk.
pub fn apply(home: &str, source: &str, plans: &[&FilePlan]) -> io::Result<Done> {
    let first = stamp();
    let mut id = first.clone();
    let mut n = 1;
    fs::create_dir_all(backups(home))?;
    let mut folder = format!("{}/{id}", backups(home));
    while let Err(error) = fs::create_dir(&folder) {
        if error.kind() != io::ErrorKind::AlreadyExists || n > 99 {
            return Err(error);
        }
        n += 1;
        id = format!("{first}-{n}");
        folder = format!("{}/{id}", backups(home));
    }
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    let mut list = format!("bezoar 1\n{}\n", crate::screen::one_line(source, 200));
    for (n, plan) in plans.iter().enumerate() {
        if let Some(bytes) = &plan.now {
            write_new(&format!("{folder}/{n}.before"), bytes)?;
        }
        if let Some(bytes) = &plan.then {
            write_new(&format!("{folder}/{n}.after"), bytes)?;
        }
        let mode = mode_of(&plan.path).unwrap_or(USUAL_MODE);
        list.push_str(&format!("{n} {} {} {mode:o} {}\n", state(&plan.now), state(&plan.then), plan.path));
    }
    write_new(&format!("{folder}/list"), list.as_bytes())?;
    sync_folder(&folder);
    sync_folder(&backups(home));

    let mut done = Done { id, written: Vec::new(), failed: Vec::new() };
    for plan in plans {
        let result = match look(&plan.path) {
            Ok(now) if now == plan.now => put(&plan.path, plan.then.as_deref(), USUAL_MODE).map_err(|error| error.to_string()),
            Ok(_) => Err("changed while bezoar was working, so it was left alone".to_string()),
            Err(problem) => Err(problem),
        };
        match result {
            Ok(()) => done.written.push(plan.path.clone()),
            Err(problem) => done.failed.push((plan.path.clone(), problem)),
        }
    }
    Ok(done)
}

/// The IDs of all backups, the oldest first.
pub fn saved(home: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(backups(home)) else { return Vec::new() };
    let mut ids: Vec<String> = entries.filter_map(|it| it.ok()).map(|it| it.file_name().to_string_lossy().into_owned()).collect();
    ids.sort();
    ids
}

/// Puts the files back as they were before an undo. A file that was edited since stays as it is.
pub fn restore(home: &str, id: &str) -> Result<Done, String> {
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return Err(format!("`{id}` isn't the ID of a backup"));
    }
    let folder = format!("{}/{id}", backups(home));
    let list = fs::read_to_string(&format!("{folder}/list")).map_err(|error| format!("can't read the backup {id}: {error}"))?;
    let mut lines = list.lines();
    if lines.next() != Some("bezoar 1") {
        return Err(format!("the backup {id} has a format that this version doesn't know"));
    }
    lines.next();
    let rows: Vec<Vec<&str>> = lines.map(|line| line.splitn(5, ' ').collect()).collect();
    if rows.iter().any(|row| row.len() != 5) {
        return Err(format!("the backup {id} is damaged, so nothing was changed"));
    }
    let mut done = Done { id: id.to_string(), written: Vec::new(), failed: Vec::new() };
    for row in rows {
        let &[n, before, after, mode, path] = row.as_slice() else { continue };
        let mode = u32::from_str_radix(mode, 8).unwrap_or(USUAL_MODE);
        let saved = |kind: &str, state: &str| -> Result<Option<Vec<u8>>, String> {
            if state == "none" {
                return Ok(None);
            }
            fs::read(&format!("{folder}/{n}.{kind}")).map(Some).map_err(|error| format!("its copy can't be read: {error}"))
        };
        let result = (|| {
            let (before, after) = (saved("before", before)?, saved("after", after)?);
            match undo::next_step(&before, &after, &look(path)?) {
                Step::Nothing => Ok(()),
                Step::PutBack => put(path, before.as_deref(), mode).map_err(|error| error.to_string()),
                Step::Refuse => Err("was edited after the undo, so it was left alone".to_string()),
            }
        })();
        match result {
            Ok(()) => done.written.push(path.to_string()),
            Err(problem) => done.failed.push((path.to_string(), problem)),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(11_016), (2000, 2, 29));
        assert_eq!(date(20_811), (2026, 12, 24));
    }
}
