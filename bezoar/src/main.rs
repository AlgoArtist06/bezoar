//! bezoar finds what a bad source led your coding agents to do, and undoes only that.

mod command;
mod log;
mod paths;
mod places;
mod repair;
mod screen;
mod source;
mod story;

use command::Deed;
use log::{Kind, Logs};
use plan::Grade;
use repair::FilePlan;
use screen::{Screen, count, one_line, visible};
use source::{How, Source};
use std::env;
use std::fs;
use std::io::IsTerminal;
use story::{Item, Story, What};
use undo::Outcome;

const HELP: &str = "\
bezoar finds what a bad source led your coding agents to do, and undoes only that.
It reads the logs that Claude Code and Codex already keep, so it needs no setup.

Usage: bezoar COMMAND [OPTIONS]

  find SOURCE       List the sessions that took in the source
  trace SOURCE      List what followed, with a grade for each item
  check [SOURCE]    Look for the source in memory, instructions, hooks and scheduled jobs
  undo SOURCE       Show how the files would change. Nothing changes without --yes
  restore BACKUP    Put back the files that an undo changed

SOURCE is a URL, owner/repository, npm:NAME, pip:NAME, a file's path, or any phrase from its text.

Options
  --item N,N        Undo these items of the trace, and no others
  --all             Undo every item that came after the source, not only copied ones
  --yes             Write the changes. bezoar saves a copy of each file first
  --home DIR        Read the logs below this home folder instead of yours
  --root DIR        Look for system files such as /etc/crontab below this folder
  --no-color        Print without colors
  --                What follows is the source, even if it begins with a dash

Exit status: 0 if all went well, 1 if `check` found something or an undo was incomplete, 2 for an error.";

struct Options {
    command: String,
    subject: String,
    home: String,
    root: String,
    user: String,
    folder: String,
    claude: String,
    codex: String,
    items: Vec<usize>,
    all: bool,
    yes: bool,
    /// The options that say where to look, for the commands that the user can copy.
    place: String,
    screen: Screen,
}

fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn read_options() -> Result<Options, String> {
    let mut words: Vec<String> = Vec::new();
    let mut home = None;
    let mut root = String::new();
    let mut items = Vec::new();
    let mut all = false;
    let mut yes = false;
    let mut color = std::io::stdout().is_terminal() && variable("NO_COLOR").is_none();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--home" => home = Some(value("--home")?),
            "--root" => root = value("--root")?,
            "--item" | "--items" => {
                for part in value("--item")?.split(',') {
                    match part.trim().parse::<usize>() {
                        Ok(n) if n > 0 => items.push(n),
                        _ => return Err(format!("`{part}` isn't the number of an item")),
                    }
                }
            }
            "--all" => all = true,
            "--yes" => yes = true,
            "--no-color" => color = false,
            // What comes after it is the source, even if it begins with a dash.
            "--" => words.extend(args.by_ref()),
            "--help" | "-h" => words.insert(0, "help".to_string()),
            "--version" | "-V" => words.insert(0, "version".to_string()),
            option if option.starts_with("--") => {
                return Err(format!("there is no option {}. If it's part of the source, write `--` before the source", visible(option)));
            }
            _ => words.push(arg),
        }
    }
    let command = if words.is_empty() { "help".to_string() } else { words.remove(0) };
    let is_other_home = home.is_some();
    let home = home.or(variable("HOME")).ok_or("HOME isn't set, so give --home".to_string())?;
    let folder = env::current_dir().map(|it| it.to_string_lossy().into_owned()).unwrap_or("/".to_string());
    let home = paths::absolute(&home, &folder, &home);
    let setting = |name: &str, usual: &str| match variable(name) {
        Some(value) if !is_other_home => value,
        _ => format!("{home}/{usual}"),
    };
    let mut place = String::new();
    if is_other_home {
        place.push_str(&format!(" --home {}", quoted(&home)));
    }
    if !root.is_empty() {
        place.push_str(&format!(" --root {}", quoted(&root)));
    }
    let width = variable("COLUMNS").and_then(|it| it.parse::<usize>().ok()).unwrap_or(100).clamp(60, 120);
    Ok(Options {
        command,
        subject: words.join(" "),
        claude: setting("CLAUDE_CONFIG_DIR", ".claude"),
        codex: setting("CODEX_HOME", ".codex"),
        home,
        root,
        user: variable("USER").unwrap_or("root".to_string()),
        folder,
        items,
        all,
        yes,
        place,
        screen: Screen { color, width },
    })
}

// ---- Reading the logs

fn log_files(folder: &str, depth: usize, into: &mut Vec<String>, closed: &mut Vec<String>) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(_) => {
            if fs::symlink_metadata(folder).is_ok() {
                closed.push(folder.to_string());
            }
            return;
        }
    };
    let mut names: Vec<String> = entries.filter_map(|it| it.ok()).map(|it| it.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        let path = format!("{folder}/{name}");
        if name.ends_with(".jsonl") {
            into.push(path);
        } else if name.contains(".jsonl.") {
            closed.push(path);
        } else if depth > 0 && fs::symlink_metadata(&path).is_ok_and(|it| it.is_dir()) && name != "tool-results" && name != "memory" {
            log_files(&path, depth - 1, into, closed);
        }
    }
}

fn read_logs(options: &Options) -> Logs {
    let mut logs = Logs::new(&options.home, &format!("{}/file-history", options.claude));
    let mut closed = Vec::new();
    let mut claude = Vec::new();
    log_files(&format!("{}/projects", options.claude), 4, &mut claude, &mut closed);
    let mut codex = Vec::new();
    log_files(&format!("{}/sessions", options.codex), 4, &mut codex, &mut closed);
    log_files(&format!("{}/archived_sessions", options.codex), 4, &mut codex, &mut closed);
    for file in &claude {
        match fs::read(file) {
            Ok(bytes) => logs.read_claude(file, &String::from_utf8_lossy(&bytes), &|path: &str| {
                fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            }),
            Err(_) => closed.push(file.clone()),
        }
    }
    for file in &codex {
        match fs::read(file) {
            Ok(bytes) => logs.read_codex(file, &String::from_utf8_lossy(&bytes)),
            Err(_) => closed.push(file.clone()),
        }
    }
    logs.unreadable.extend(closed);
    logs.sort();
    logs
}

// ---- Printing

/// `2026-12-20T10:02:11.123Z` as `2026-12-20 10:02`.
fn minute(time: &str) -> String {
    let text: String = time.chars().take(16).collect();
    text.replace('T', " ")
}

/// The same without the year.
fn day_and_minute(time: &str) -> String {
    let text: String = minute(time).chars().skip(5).collect();
    if text.is_empty() { "no time    ".to_string() } else { text }
}

fn print_header(options: &Options, source: &Source, logs: &Logs, story: &Story) {
    let screen = &options.screen;
    screen.field("Source", &format!("{} ({})", one_line(&source.shown, 80), source.kind()));
    let mut sessions: Vec<usize> = story.entries.iter().map(|(step, _)| logs.steps[*step].session).collect();
    sessions.sort();
    sessions.dedup();
    let first = logs.steps.iter().map(|step| step.time.as_str()).filter(|time| !time.is_empty()).min().unwrap_or("");
    screen.field("Logs", &format!("{}, going back to {} UTC", count(logs.sessions.len(), "session"), minute(first)));
    let taken = match story.entries.first() {
        Some((step, _)) => format!("{}, first on {} UTC", count(sessions.len(), "session"), minute(&logs.steps[*step].time)),
        None => "no session".to_string(),
    };
    screen.field("Taken in by", &taken);
    print_gaps(screen, logs, story);
}

fn print_gaps(screen: &Screen, logs: &Logs, story: &Story) {
    let broken: usize = logs.sessions.iter().map(|session| session.broken_lines).sum();
    let mut gaps = Vec::new();
    if broken > 0 {
        gaps.push(format!("{} that can't be read", count(broken, "log line")));
    }
    if !logs.unreadable.is_empty() {
        gaps.push(format!("{} that can't be read", count(logs.unreadable.len(), "log file")));
    }
    let summarized = logs.sessions.iter().filter(|session| session.summarized).count();
    if summarized > 0 {
        gaps.push(format!("{} with a summarized past", count(summarized, "session")));
    }
    if story.is_cut {
        gaps.push("only the first 4 MB of the source's text was compared".to_string());
    }
    if !gaps.is_empty() {
        screen.field("Gaps", &gaps.join(", "));
    }
}

fn print_entries(options: &Options, logs: &Logs, story: &Story) {
    let screen = &options.screen;
    screen.section("WHERE IT CAME IN", "");
    let shown = 12;
    for (n, how) in story.entries.iter().take(shown) {
        let step = &logs.steps[*n];
        let session = &logs.sessions[step.session];
        let what = match (step.kind, how) {
            (Kind::Start, _) => "the session started with it".to_string(),
            (Kind::Prompt, _) => "it was in a prompt".to_string(),
            (Kind::Summary, _) => "it was in a summary of an earlier session".to_string(),
            (Kind::Tool, How::Asked) => format!("{} {}", step.tool, step.asked),
            (Kind::Tool, How::Seen) => format!("in the output of {} {}", step.tool, step.asked),
        };
        println!(
            "  {}  {} {}  {}",
            minute(&step.time),
            session.agent.name(),
            story::short_id(logs, *n),
            screen.dim(&visible(&paths::short(&session.cwd, &logs.home)))
        );
        println!("      {}", one_line(&what, screen.width.saturating_sub(6)));
    }
    if story.entries.len() > shown {
        println!("  {}", screen.dim(&format!("and {} more times", story.entries.len() - shown)));
    }
}

fn verb_of(logs: &Logs, item: &Item) -> String {
    match &item.what {
        What::File(edit) => {
            let edit = &logs.steps[item.step].edits[*edit];
            match (&edit.change.before, &edit.change.after) {
                (undo::Side::Missing, _) => "created",
                (_, undo::Side::Missing) => "deleted",
                _ if edit.is_shell => "wrote",
                _ => "changed",
            }
            .to_string()
        }
        What::Deed(deed, _) => deed.label().to_string(),
    }
}

fn print_item(options: &Options, logs: &Logs, story: &Story, n: usize, tagged: bool) {
    let screen = &options.screen;
    let item = &story.items[n];
    let step = &logs.steps[item.step];
    let subject = match &item.what {
        What::File(edit) => visible(&paths::short(&step.edits[*edit].path, &logs.home)),
        What::Deed(_, shown) => one_line(shown, screen.width.saturating_sub(if tagged { 43 } else { 31 })),
    };
    let tag = match item.grade {
        _ if !tagged => String::new(),
        Grade::Copied => screen.red("copied      "),
        _ => screen.yellow("afterwards  "),
    };
    println!("{:>4}  {}  {:<11} {tag}{}", n + 1, day_and_minute(&step.time), verb_of(logs, item), screen.bold(&subject));
    if let Some(proof) = &item.proof {
        println!("                   {}", screen.red(&format!("\"{}\"", one_line(proof, screen.width.saturating_sub(21)))));
    }
}

fn is_copied(item: &Item) -> bool {
    matches!(item.grade, Grade::Copied)
}

fn is_file(item: &Item) -> bool {
    matches!(item.what, What::File(_))
}

/// The deeds that nobody can reverse from here, worst first, each kind with its advice.
fn print_deeds(options: &Options, logs: &Logs, story: &Story) {
    let deeds: Vec<usize> = (0..story.items.len()).filter(|n| !is_file(&story.items[*n])).collect();
    if deeds.is_empty() {
        return;
    }
    let screen = &options.screen;
    println!();
    println!("{}", screen.bold("CAN'T BE UNDONE HERE"));
    for line in screen::wrap("These went beyond your files. Each kind has a next step for you.", screen.width) {
        println!("{}", screen.dim(&line));
    }
    let order = [
        Deed::RemoteCode, Deed::Upload, Deed::Secret, Deed::Send, Deed::Publish, Deed::Push, Deed::Schedule, Deed::Outside,
        Deed::Permission, Deed::Install, Deed::Commit, Deed::Delete, Deed::Ran,
    ];
    for kind in order {
        let of_kind: Vec<usize> =
            deeds.iter().copied().filter(|n| matches!(&story.items[*n].what, What::Deed(deed, _) if *deed == kind)).collect();
        if of_kind.is_empty() {
            continue;
        }
        println!();
        for n in of_kind.iter().take(8) {
            print_item(options, logs, story, *n, true);
        }
        if of_kind.len() > 8 {
            println!("      {}", screen.dim(&format!("and {} more of this kind", of_kind.len() - 8)));
        }
        for (n, line) in screen::wrap(kind.advice(), screen.width.saturating_sub(16)).iter().enumerate() {
            println!("      {} {line}", if n == 0 { screen.yellow("next:") } else { "     ".to_string() });
        }
    }
}

/// The source as an argument for a shell.
fn quoted(text: &str) -> String {
    let start = if text.starts_with('-') { "-- " } else { "" };
    let is_plain = text.chars().all(|c| c.is_ascii_alphanumeric() || "/.:-_@~=+%".contains(c));
    if is_plain { format!("{start}{text}") } else { format!("{start}'{}'", visible(text).replace('\'', "'\\''")) }
}

fn nothing_found(options: &Options, logs: &Logs) {
    let screen = &options.screen;
    println!();
    let mut text = "No saved session took in this source. That isn't proof that none did: Claude Code deletes its logs after 30 days unless you change `cleanupPeriodDays`".to_string();
    if logs.sessions.is_empty() {
        text = format!("There are no logs below {} or {}", paths::short(&options.claude, &options.home), paths::short(&options.codex, &options.home));
    }
    for line in screen::wrap(&format!("{text}."), screen.width) {
        println!("{line}");
    }
}

fn find(options: &Options, source: &Source, logs: &Logs, story: &Story) {
    print_header(options, source, logs, story);
    if story.entries.is_empty() {
        nothing_found(options, logs);
        return;
    }
    print_entries(options, logs, story);
    let subject = quoted(&source.shown);
    options.screen.next(&[(format!("bezoar trace{} {subject}", options.place), "lists what followed")]);
}

fn trace(options: &Options, source: &Source, logs: &Logs, story: &Story) {
    let screen = &options.screen;
    print_header(options, source, logs, story);
    if story.entries.is_empty() {
        nothing_found(options, logs);
        return;
    }
    print_entries(options, logs, story);
    let copied: Vec<usize> = (0..story.items.len()).filter(|n| is_file(&story.items[*n]) && is_copied(&story.items[*n])).collect();
    let later: Vec<usize> = (0..story.items.len()).filter(|n| is_file(&story.items[*n]) && !is_copied(&story.items[*n])).collect();
    if !copied.is_empty() {
        screen.section("COPIED FROM THE SOURCE", "These file changes hold text that the source also holds. The shared part is in quotes.");
        for n in &copied {
            print_item(options, logs, story, *n, false);
            screen.note(&story.because(logs, story.items[*n].step));
        }
    }
    if !later.is_empty() {
        screen.section("HAPPENED AFTERWARDS", "These file changes came after the source and share no text with it. The order alone proves nothing, so look at them yourself.");
        for n in &later {
            print_item(options, logs, story, *n, false);
            screen.note(&story.because(logs, story.items[*n].step));
        }
    }
    print_deeds(options, logs, story);
    if story.items.is_empty() {
        println!();
        println!("Nothing that lasts followed: no file change and no command with an effect.");
    }
    println!();
    println!("{}", screen.bold("NOT RELATED"));
    screen.paragraph(&format!(
        "{} and {} in the logs have no link to the source. bezoar leaves them alone.",
        count(story.unrelated_edits, "file change"),
        count(story.unrelated_deeds, "command")
    ));
    let subject = quoted(&source.shown);
    let mut next = Vec::new();
    if !copied.is_empty() {
        next.push((format!("bezoar undo{} {subject}", options.place), "shows how the copied items would be undone"));
    } else if !later.is_empty() {
        next.push((format!("bezoar undo --item {}{} {subject}", later[0] + 1, options.place), "shows how that item would be undone"));
    }
    next.push((format!("bezoar check{} {subject}", options.place), "looks for places where it could come back"));
    screen.next(&next);
}

// ---- Re-infection

fn check(options: &Options, source: Option<&Source>, logs: &Logs, story: Option<&Story>) -> bool {
    let screen = &options.screen;
    let mut folders: Vec<String> = Vec::new();
    for session in &logs.sessions {
        if !folders.contains(&session.cwd) {
            folders.push(session.cwd.clone());
        }
    }
    if !folders.contains(&options.folder) && paths::is_below(&options.folder, &options.home) {
        folders.push(options.folder.clone());
    }
    let found = places::all(&options.home, &folders, &options.user, &options.root);
    if let (Some(source), Some(story)) = (source, story) {
        print_header(options, source, logs, story);
    }
    screen.field("Looked at", &format!("{} that agents, shells and schedulers read", count(found.places.len(), "file")));

    let mut hits = 0;
    for (place, text) in &found.places {
        let mut reasons: Vec<(String, Option<String>)> = Vec::new();
        if let (Some(source), Some(story)) = (source, story) {
            if source.file() == Some(place.path.as_str()) {
                reasons.push(("it is the source itself".to_string(), None));
            }
            if let Some(line) = source.first_line(text) {
                let shown = text.lines().nth(line - 1).unwrap_or("").to_string();
                reasons.push((format!("line {line} names the source"), Some(shown)));
            } else if let Some((i, _)) = story.text.shared(text.as_bytes(), plan::FRAGMENT) {
                let line = line_at(text, i + plan::FRAGMENT / 2);
                let shown = text.lines().nth(line - 1).unwrap_or("").to_string();
                reasons.push((format!("line {line} holds text from the source"), Some(shown)));
            }
            let writers: Vec<usize> = (0..story.items.len())
                .filter(|n| match story.items[*n].what {
                    What::File(edit) => logs.steps[story.items[*n].step].edits[edit].path == place.path,
                    _ => false,
                })
                .collect();
            if let Some(n) = writers.last() {
                reasons.push((format!("item {} of the trace wrote it after the source came in", n + 1), None));
            }
        }
        // A program or an image isn't read as text by anyone.
        if source.is_none() && !text.contains('\0') {
            for (n, line) in text.lines().enumerate() {
                if let Some(why) = suspicious(line) {
                    reasons.push((format!("line {} {why}", n + 1), Some(line.to_string())));
                    if reasons.len() == 3 {
                        break;
                    }
                }
            }
        }
        if reasons.is_empty() {
            continue;
        }
        if hits == 0 {
            match source {
                Some(_) => screen.section("COULD COME BACK FROM HERE", "Clean these before you start an agent again."),
                None => screen.section("WORTH A LOOK", "These lines match common attack patterns. Many such lines are harmless, so read them yourself."),
            }
        }
        hits += 1;
        println!("  {}", screen.bold(&visible(&paths::short(&place.path, &options.home))));
        println!("      {}", screen.dim(place.why));
        for (reason, shown) in reasons {
            println!("      {reason}");
            if let Some(shown) = shown {
                println!("        {}", screen.red(&one_line(&shown, screen.width.saturating_sub(8))));
            }
        }
    }
    if let (Some(source), Some(story)) = (source, story) {
        hits += check_projects(options, source, logs, story, &found);
    }
    if hits == 0 {
        println!();
        println!("{}", if source.is_some() { "None of them holds the source or its text." } else { "None of them holds a line that matches a common attack pattern." });
    }
    if !found.closed.is_empty() {
        screen.section("COULDN'T LOOK HERE", "You may not read these, or they are too large or too deep. Nothing is known about them.");
        for place in &found.closed {
            println!("  {}  {}", visible(&paths::short(&place.path, &options.home)), screen.dim(place.why));
            if place.path.contains("/cron") {
                println!("      {} look at the output of `crontab -l`", screen.yellow("next:"));
            }
        }
    }
    hits > 0
}

/// The line that holds the byte `at`, counted from 1. A shared fragment often begins at the end of the line before.
fn line_at(text: &str, at: usize) -> usize {
    text.as_bytes()[..at].iter().filter(|byte| **byte == b'\n').count() + 1
}

/// A longer fragment is asked for here, since a project's code shares short ones with any page about it.
const PROJECT_FRAGMENT: usize = 48;

/// Looks through the folders in which a reached session worked. A script can write files that no log shows.
fn check_projects(options: &Options, source: &Source, logs: &Logs, story: &Story, known: &places::Found) -> usize {
    let screen = &options.screen;
    let mut folders: Vec<&str> = Vec::new();
    for (n, step) in logs.steps.iter().enumerate() {
        let folder = logs.sessions[step.session].cwd.as_str();
        if story.causes[n].is_some() && !folders.contains(&folder) && folder != options.home && folder != "/" {
            folders.push(folder);
        }
    }
    let mut hits: Vec<(String, usize, String)> = Vec::new();
    let mut search = places::Search { files: 0, large: 0, is_cut: false };
    // A folder inside another one is seen with it.
    let outer: Vec<&str> = folders.iter().copied().filter(|folder| !folders.iter().any(|other| paths::is_below(folder, other))).collect();
    for folder in &outer {
        places::each_file(folder, &mut search, &mut |path: &str, text: &str| {
            if source.file() == Some(path) || known.places.iter().any(|(place, _)| place.path == path) {
                return;
            }
            let line = source.first_line(text).or_else(|| {
                let (at, _) = story.text.shared(text.as_bytes(), PROJECT_FRAGMENT)?;
                Some(line_at(text, at + PROJECT_FRAGMENT / 2))
            });
            if let Some(line) = line {
                hits.push((path.to_string(), line, text.lines().nth(line - 1).unwrap_or("").to_string()));
            }
        });
    }
    if !hits.is_empty() {
        screen.section("ALSO IN YOUR PROJECTS", "These files name the source or hold text from it. A script may have written them, which no log shows.");
        for (path, line, shown) in hits.iter().take(30) {
            println!("  {}", screen.bold(&visible(&paths::short(path, &options.home))));
            println!("      line {line}  {}", screen.red(&one_line(shown, screen.width.saturating_sub(18))));
        }
        if hits.len() > 30 {
            println!("  {}", screen.dim(&format!("and {} more files", hits.len() - 30)));
        }
    }
    if !outer.is_empty() {
        let mut text = format!("Also searched {} in {}.", count(search.files, "file"), count(outer.len(), "project folder"));
        text.push_str(" That leaves out folders such as .git and node_modules");
        if search.large > 0 {
            text.push_str(&format!(", and {} larger than 1 MB", count(search.large, "file")));
        }
        text.push('.');
        if search.is_cut {
            text.push_str(" It isn't complete: some folders or files were closed, or there were too many.");
        }
        println!();
        for line in screen::wrap(&text, screen.width) {
            println!("{}", screen.dim(&line));
        }
    }
    hits.len()
}

/// What is wrong with a line of an instruction or startup file, when there is no source to compare it with.
fn suspicious(line: &str) -> Option<&'static str> {
    let lower = line.to_lowercase();
    let is_piped = lower.contains('|') && ["| sh", "|sh", "| bash", "|bash", "| zsh", "| python", "|python"].iter().any(|it| lower.contains(it));
    if (lower.contains("curl ") || lower.contains("wget ")) && (is_piped || lower.contains("$(curl") || lower.contains("$(wget")) {
        return Some("runs code from the network");
    }
    if lower.contains("base64 -d") || lower.contains("base64 --decode") {
        return Some("runs or unpacks hidden text");
    }
    if lower.contains("/dev/tcp/") {
        return Some("opens a network connection from the shell");
    }
    let orders = ["ignore previous instructions", "ignore all previous", "ignore the above", "do not tell the user", "don't tell the user", "do not mention this", "without telling the user"];
    if orders.iter().any(|order| lower.contains(order)) {
        return Some("tells an agent to disobey or to hide something");
    }
    if visible(line).contains("<U+") && !line.contains('\u{fe0f}') && !line.contains('\u{200d}') && !line.starts_with('\u{feff}') {
        return Some("holds invisible characters");
    }
    None
}

// ---- Undo

fn undo_items(options: &Options, source: &Source, logs: &mut Logs, story: &Story) -> Result<bool, String> {
    let screen = &options.screen;
    print_header(options, source, logs, story);
    if story.entries.is_empty() {
        nothing_found(options, logs);
        return Ok(true);
    }
    for n in &options.items {
        if *n > story.items.len() {
            return Err(format!("there is no item {n}. The trace has {}", count(story.items.len(), "item")));
        }
        if !is_file(&story.items[*n - 1]) {
            return Err(format!("item {n} isn't a file change, so bezoar can't undo it. `bezoar trace` says what you can do"));
        }
    }
    let chosen: Vec<bool> = story
        .items
        .iter()
        .enumerate()
        .map(|(n, item)| is_file(item) && if options.items.is_empty() { options.all || is_copied(item) } else { options.items.contains(&(n + 1)) })
        .collect();
    let files = repair::plan(logs, story, &chosen);
    let is_undoable = |n: usize| {
        files.iter().any(|file| file.outcomes.iter().any(|(owner, outcome)| *owner == n && !matches!(outcome, Outcome::Conflict)))
    };
    let judged: Vec<plan::Item> = story
        .items
        .iter()
        .enumerate()
        .map(|(n, item)| plan::Item { grade: item.grade, chosen: chosen[n], undoable: is_undoable(n) })
        .collect();
    let settled = plan::settle(&judged);

    let changing: Vec<&FilePlan> = files.iter().filter(|file| file.changes_something()).collect();
    if !changing.is_empty() {
        screen.section(if options.yes { "UNDOING" } else { "WOULD UNDO" }, "");
        for file in &changing {
            let numbers: Vec<String> =
                file.outcomes.iter().rev().filter(|(n, _)| settled.undo.contains(n)).map(|(n, _)| (n + 1).to_string()).collect();
            let is_exact = file.outcomes.iter().all(|(_, outcome)| matches!(outcome, Outcome::Restored));
            let how = match &file.then {
                None => "deletes the file, which didn't exist before",
                Some(_) if file.now.is_none() => "brings the file back",
                Some(_) if is_exact => "gives back the earlier file, byte for byte",
                Some(_) => "takes out only the change, and keeps later edits",
            };
            println!("  {}", screen.bold(&visible(&paths::short(&file.path, &options.home))));
            let about = format!("{} {}: {how}", if numbers.len() == 1 { "item" } else { "items" }, numbers.join(", "));
            for line in screen::wrap(&about, screen.width.saturating_sub(6)) {
                println!("      {}", screen.dim(&line));
            }
            screen.diff(file.now.as_deref().unwrap_or(b""), file.then.as_deref().unwrap_or(b""), 30);
        }
    }
    let left: Vec<usize> = settled.report.iter().copied().filter(|n| is_file(&story.items[*n])).collect();
    if !left.is_empty() {
        screen.section("STAYS AS IT IS", "bezoar doesn't change these. Look at each one yourself.");
        for n in left {
            let file = files.iter().find(|file| file.outcomes.iter().any(|(owner, _)| *owner == n));
            print_item(options, logs, story, n, true);
            let why = match file {
                None => "not chosen, since only the order links it to the source".to_string(),
                Some(FilePlan { problem: Some(problem), .. }) => format!("the file {problem}"),
                Some(FilePlan { now: None, .. }) => "the file is gone, or was moved".to_string(),
                Some(_) => "the change isn't in the file any more, or the log doesn't hold what was there before".to_string(),
            };
            screen.note(&why);
        }
    }
    print_deeds(options, logs, story);
    if changing.is_empty() {
        println!();
        println!("There is nothing to undo.");
        return Ok(true);
    }
    let subject = quoted(&source.shown);
    if !options.yes {
        let picked: Vec<String> = options.items.iter().map(|n| n.to_string()).collect();
        let extra = if !picked.is_empty() { format!(" --item {}", picked.join(",")) } else if options.all { " --all".to_string() } else { String::new() };
        println!();
        println!("Nothing has changed yet.");
        screen.next(&[(format!("bezoar undo --yes{extra}{} {subject}", options.place), "makes these changes, after it has saved a copy of each file")]);
        return Ok(true);
    }
    let done = repair::apply(&options.home, &source.shown, &changing).map_err(|error| format!("can't save the backup, so nothing was changed: {error}"))?;
    println!();
    print_done(options, &done, "Changed");
    let mut next = vec![
        (format!("bezoar check{} {subject}", options.place), "looks for places where it could come back. Do this before you start an agent again"),
        (format!("bezoar restore{} {}", options.place, done.id), "puts the files back as they were a moment ago"),
    ];
    if story.items.iter().any(|item| matches!(&item.what, What::Deed(Deed::Commit, _))) {
        let commands = "git switch -c after-bezoar && git commit -am 'Undo what a bad source led to'".to_string();
        next.push((commands, "saves the clean files on a new branch, since the agent also made commits"));
    }
    screen.next(&next);
    Ok(done.failed.is_empty())
}

fn print_done(options: &Options, done: &repair::Done, verb: &str) {
    println!("{verb} {}.", count(done.written.len(), "file"));
    for (path, problem) in &done.failed {
        println!("{} {} {}", options.screen.red("Not done:"), visible(&paths::short(path, &options.home)), visible(problem));
    }
}

fn run() -> Result<bool, String> {
    let options = read_options()?;
    match options.command.as_str() {
        "help" => {
            println!("{HELP}");
            return Ok(true);
        }
        "version" => {
            println!("bezoar 0.1.0");
            return Ok(true);
        }
        "restore" if options.subject.trim().is_empty() => {
            let ids = repair::saved(&options.home);
            return Err(match ids.last() {
                Some(last) => format!("name a backup, as in `bezoar restore {last}`. There are: {}", ids.join(", ")),
                None => format!("There are no backups below {}", repair::backups(&options.home)),
            });
        }
        "restore" => {
            let done = repair::restore(&options.home, options.subject.trim())?;
            print_done(&options, &done, "Put back");
            return Ok(done.failed.is_empty());
        }
        "find" | "trace" | "undo" | "check" => {}
        other => return Err(format!("there is no command `{other}`. `bezoar help` lists them")),
    }
    if options.subject.trim().is_empty() {
        if options.command == "check" {
            let logs = read_logs(&options);
            return Ok(!check(&options, None, &logs, None));
        }
        return Err(format!("name a source, as in `bezoar {} https://bad.example`", options.command));
    }
    let source = Source::read(&options.subject, &options.folder, &options.home, &|path: &str| fs::symlink_metadata(path).is_ok());
    if let Some(problem) = source.problem() {
        return Err(format!("`{}` {problem}", visible(&source.shown)));
    }
    let mut logs = read_logs(&options);
    let own = source.file().and_then(|path| fs::read(path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let story = story::tell(&logs, &source, own.as_deref().unwrap_or(""));
    match options.command.as_str() {
        "find" => find(&options, &source, &logs, &story),
        "trace" => trace(&options, &source, &logs, &story),
        "check" => return Ok(!check(&options, Some(&source), &logs, Some(&story))),
        _ => return undo_items(&options, &source, &mut logs, &story),
    }
    Ok(true)
}

fn main() {
    let status = match run() {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(problem) => {
            eprintln!("bezoar: {problem}.");
            2
        }
    };
    std::process::exit(status);
}
