//! What the saved logs of Claude Code and Codex say happened, in one form for both.

use crate::command::{self, Wrote};
use crate::paths;
use json::Json;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use undo::{Change, Hunk, Side};

#[derive(Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

pub struct Session {
    pub agent: Agent,
    pub id: String,
    pub cwd: String,
    /// Lines that aren't JSON, as after a crash or a power cut.
    pub broken_lines: usize,
    /// Whether the agent replaced its history with a summary, which hides where a text came from.
    pub summarized: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The session began, and the agent read its instruction files.
    Start,
    Prompt,
    Summary,
    Tool,
}

pub struct Edit {
    pub path: String,
    pub change: Change,
    /// The text that the change added.
    pub added: String,
    pub is_shell: bool,
}

pub struct Step {
    pub session: usize,
    pub time: String,
    pub kind: Kind,
    pub tool: String,
    /// What the agent asked for, such as a URL, a path or a command.
    pub asked: String,
    /// What came back.
    pub given: String,
    pub reads: Vec<String>,
    /// Things other than files that later steps can read, such as a subagent's answer.
    pub hands_over: Vec<String>,
    pub edits: Vec<Edit>,
    pub command: Option<command::Reading>,
    /// Whether an outside service was asked to change something.
    pub outside: bool,
    pub failed: bool,
}

impl Step {
    fn new(session: usize, time: &str, kind: Kind, tool: &str) -> Step {
        Step {
            session,
            time: time.to_string(),
            kind,
            tool: tool.to_string(),
            asked: String::new(),
            given: String::new(),
            reads: Vec::new(),
            hands_over: Vec::new(),
            edits: Vec::new(),
            command: None,
            outside: false,
            failed: false,
        }
    }
}

pub struct Logs {
    pub home: String,
    /// Where Claude Code keeps its copies of files from before each edit.
    pub history: String,
    pub sessions: Vec<Session>,
    pub steps: Vec<Step>,
    /// Log files that couldn't be read at all.
    pub unreadable: Vec<String>,
    /// Tool calls that a log already showed, since a resumed session copies the old ones.
    seen: HashSet<String>,
}

/// A tool call that has no result yet: the record that holds it, and its place there.
struct Call {
    name: String,
    record: Rc<Json>,
    place: usize,
    time: String,
}

impl Call {
    fn input(&self) -> &Json {
        self.record.get("message").get("content").list()[self.place].get("input")
    }
}

fn hunk(old: &str, new: &str) -> Hunk {
    Hunk { old: old.as_bytes().to_vec(), new: new.as_bytes().to_vec() }
}

fn holds(text: &str) -> Side {
    Side::Holds(text.as_bytes().to_vec())
}

/// The lines of `new` that `old` doesn't have.
fn added_lines(old: &str, new: &str) -> String {
    let known: HashSet<&str> = old.lines().collect();
    let mut added = String::new();
    for line in new.lines() {
        if !known.contains(line) {
            added.push_str(line);
            added.push('\n');
        }
    }
    added
}

/// The hunks of a unified diff, and the text that it adds.
fn read_diff(diff: &str) -> (Vec<Hunk>, String) {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut old = String::new();
    let mut new = String::new();
    let mut added = String::new();
    let mut open = false;
    let mut last = ' ';
    for line in diff.lines() {
        if line.starts_with("@@") {
            if open {
                hunks.push(hunk(&old, &new));
                old.clear();
                new.clear();
            }
            open = true;
            continue;
        }
        if !open {
            continue;
        }
        let mut chars = line.chars();
        let sign = chars.next().unwrap_or(' ');
        let rest = chars.as_str();
        match sign {
            '+' => {
                new.push_str(rest);
                new.push('\n');
                added.push_str(rest);
                added.push('\n');
            }
            '-' => {
                old.push_str(rest);
                old.push('\n');
            }
            // The line before it has no line break at its end.
            '\\' => {
                if last != '+' {
                    old.pop();
                }
                if last != '-' {
                    new.pop();
                }
            }
            _ => {
                old.push_str(rest);
                old.push('\n');
                new.push_str(rest);
                new.push('\n');
            }
        }
        last = sign;
    }
    if open {
        hunks.push(hunk(&old, &new));
    }
    (hunks, added)
}

/// Claude Code's `structuredPatch`, as the same hunks.
fn read_patch(patch: &Json) -> Vec<Hunk> {
    let mut diff = String::new();
    for part in patch.list() {
        diff.push_str("@@\n");
        for line in part.get("lines").list() {
            diff.push_str(line.str());
            diff.push('\n');
        }
    }
    read_diff(&diff).0
}

fn shell_edits(reading: &command::Reading) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (path, wrote) in &reading.writes {
        let (after, ways, added) = match wrote {
            Wrote::Whole(text) => (holds(text), Vec::new(), text.clone()),
            Wrote::Added(text) => (Side::Unknown, vec![vec![hunk("", text)]], text.clone()),
            Wrote::Unknown => (Side::Unknown, Vec::new(), String::new()),
        };
        let change = Change { chosen: false, before: Side::Unknown, after, ways };
        edits.push(Edit { path: path.clone(), change, added, is_shell: true });
    }
    edits
}

impl Logs {
    pub fn new(home: &str, history: &str) -> Logs {
        Logs { home: home.to_string(), history: history.to_string(), sessions: Vec::new(), steps: Vec::new(), unreadable: Vec::new(), seen: HashSet::new() }
    }

    fn begin(&mut self, agent: Agent, id: &str, cwd: &str, time: &str) -> usize {
        let session = self.sessions.len();
        self.sessions.push(Session {
            agent,
            id: id.to_string(),
            cwd: cwd.to_string(),
            broken_lines: 0,
            summarized: false,
        });
        let mut start = Step::new(session, time, Kind::Start, "start");
        start.reads = instruction_files(agent, cwd, &self.home);
        self.steps.push(start);
        session
    }

    fn run_command(&self, step: &mut Step, command: &str, cwd: &str) {
        let reading = command::read(command, cwd, &self.home);
        step.asked = command.to_string();
        step.reads.extend(reading.reads.iter().cloned());
        step.edits.extend(shell_edits(&reading));
        step.command = Some(reading);
    }

    // ---- Claude Code

    /// `file` is `ID.jsonl`, or `ID/subagents/agent-NAME.jsonl` for a subagent. `open` gives a file's text.
    pub fn read_claude(&mut self, file: &str, text: &str, open: &dyn Fn(&str) -> Option<String>) {
        let mut session = None;
        let mut calls: HashMap<String, Call> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut broken = 0;
        // The copy that Claude Code made of a file before it edited it: its name, and when.
        let mut copies: HashMap<String, String> = HashMap::new();
        let stem = paths::name(file).trim_end_matches(".jsonl").to_string();
        let subagent = if file.contains("/subagents/") { stem.strip_prefix("agent-").map(|it| it.to_string()) } else { None };
        // The session's own folder lies beside its log. Its name is also that of its folder of copies.
        let folder = if subagent.is_some() { paths::parent(paths::parent(file)) } else { file.trim_end_matches(".jsonl") }.to_string();
        let copies_folder = format!("{}/{}", self.history, paths::name(&folder));
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Some(record) = json::parse(line.as_bytes()) else {
                broken += 1;
                continue;
            };
            let record = Rc::new(record);
            let time = record.get("timestamp").str().to_string();
            let kind = record.get("type").str().to_string();
            match kind.as_str() {
                "file-history-snapshot" => {
                    for (path, copy) in record.get("snapshot").get("trackedFileBackups").fields() {
                        copies.insert(String::from_utf8_lossy(path).into_owned(), copy.get("backupFileName").str().to_string());
                    }
                    continue;
                }
                "file-history-delta" => {
                    let copy = record.get("backup").get("backupFileName").str().to_string();
                    copies.insert(record.get("trackingPath").str().to_string(), copy);
                    continue;
                }
                "user" | "assistant" | "system" => {}
                _ => continue,
            }
            let cwd = record.get("cwd").str().to_string();
            let at = match session {
                Some(at) => at,
                None => {
                    if cwd.is_empty() {
                        continue;
                    }
                    let at = self.begin(Agent::Claude, &stem, &cwd, &time);
                    if let Some(name) = &subagent {
                        if let Some(start) = self.steps.last_mut() {
                            start.reads.push(format!("prompt of {name}"));
                        }
                    }
                    session = Some(at);
                    at
                }
            };
            if kind == "system" {
                if record.get("subtype").str() == "compact_boundary" {
                    self.sessions[at].summarized = true;
                }
                continue;
            }
            let content = record.get("message").get("content");
            if kind == "assistant" {
                for (place, block) in content.list().iter().enumerate() {
                    if block.get("type").str() == "tool_use" {
                        let id = block.get("id").str().to_string();
                        let name = block.get("name").str().to_string();
                        if name == "Task" || name == "Agent" {
                            // The subagent starts from this text, before the call's own result comes back.
                            let mut step = Step::new(at, &time, Kind::Tool, &name);
                            step.asked = block.get("input").get("prompt").str().to_string();
                            step.hands_over.push(format!("prompt by {id}"));
                            self.steps.push(step);
                        }
                        order.push(id.clone());
                        calls.insert(id, Call { name, record: Rc::clone(&record), place, time: time.clone() });
                    }
                }
                continue;
            }
            let mut typed = content.str().to_string();
            for block in content.list() {
                match block.get("type").str() {
                    "text" => {
                        typed.push_str(block.get("text").str());
                        typed.push('\n');
                    }
                    "tool_result" => {
                        let id = block.get("tool_use_id").str().to_string();
                        if let Some(call) = calls.remove(&id) {
                            let result = record.get("toolUseResult");
                            let mut step = self.claude_step(at, &time, &call, block, result, &cwd, &|path: &str| {
                                let name = copies.get(path)?;
                                open(&inside(&copies_folder, name)?)
                            });
                            // The log holds only the start of a long output, and names the file that has all of it.
                            if let Some(path) = result.get("persistedOutputPath").text() {
                                if let Some(text) = inside(&format!("{folder}/tool-results"), paths::name(path)).and_then(|path| open(&path)) {
                                    step.given = text;
                                }
                            }
                            if let Some(name) = result.get("agentId").text() {
                                step.reads.push(format!("answer of {name}"));
                                self.link_prompt(&id, name);
                            }
                            if !self.seen.insert(id) {
                                step.edits.clear();
                                step.command = None;
                                step.outside = false;
                            }
                            self.steps.push(step);
                        }
                    }
                    _ => {}
                }
            }
            if !typed.trim().is_empty() {
                let is_summary = record.get("isCompactSummary").is_true();
                if is_summary {
                    self.sessions[at].summarized = true;
                }
                let kind = if is_summary { Kind::Summary } else { Kind::Prompt };
                let mut step = Step::new(at, &time, kind, "prompt");
                if let Some(rest) = typed.split("<task-id>").nth(1) {
                    if let Some(name) = rest.split("</task-id>").next() {
                        step.reads.push(format!("answer of {name}"));
                    }
                }
                step.given = typed;
                self.steps.push(step);
            }
        }
        // A call with no result may still have run, so it is shown, but its edits aren't known to have landed.
        for id in order {
            if let (Some(call), Some(at)) = (calls.remove(&id), session) {
                let mut step = Step::new(at, &call.time, Kind::Tool, &call.name);
                let cwd = self.sessions[at].cwd.clone();
                match call.input().get("command").text() {
                    Some(command) => self.run_command(&mut step, command, &cwd),
                    None => call.input().all_text(&mut step.asked),
                }
                if let Some(path) = edited_path(call.input()) {
                    let change = Change { chosen: false, before: Side::Unknown, after: Side::Unknown, ways: Vec::new() };
                    let path = paths::absolute(path, &cwd, &self.home);
                    let mut added = String::new();
                    call.input().all_text(&mut added);
                    if ["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&call.name.as_str()) {
                        step.edits.push(Edit { path, change, added, is_shell: false });
                    }
                }
                if self.seen.insert(id) {
                    self.steps.push(step);
                }
            }
        }
        if let Some(at) = session {
            self.sessions[at].broken_lines = broken;
            if let Some(name) = subagent {
                for step in self.steps.iter_mut() {
                    if step.session == at {
                        step.hands_over.push(format!("answer of {name}"));
                    }
                }
            }
        } else if broken > 0 {
            self.unreadable.push(file.to_string());
        }
    }

    /// Joins the prompt of the call `id` to the subagent that it started.
    fn link_prompt(&mut self, id: &str, name: &str) {
        let wanted = format!("prompt by {id}");
        for step in self.steps.iter_mut().rev() {
            if step.hands_over.contains(&wanted) {
                step.hands_over.push(format!("prompt of {name}"));
                break;
            }
        }
    }

    fn claude_step(
        &self,
        at: usize,
        time: &str,
        call: &Call,
        block: &Json,
        result: &Json,
        cwd: &str,
        copy_of: &dyn Fn(&str) -> Option<String>,
    ) -> Step {
        let mut step = Step::new(at, time, Kind::Tool, &call.name);
        step.failed = block.get("is_error").is_true();
        match result.get("file").get("content").text() {
            Some(text) => step.given = text.to_string(),
            None => {
                block.get("content").all_text(&mut step.given);
                if let Some(text) = result.get("stdout").text() {
                    if text.len() > step.given.len() {
                        step.given = text.to_string();
                    }
                }
            }
        }
        let input = call.input();
        if let Some(command) = input.get("command").text() {
            self.run_command(&mut step, command, cwd);
            return step;
        }
        let path = edited_path(input).map(|path| paths::absolute(path, cwd, &self.home));
        match call.name.as_str() {
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                let Some(path) = path else { return step };
                step.asked = path.clone();
                if !step.failed {
                    let copy = copy_of(&path);
                    step.edits.push(self.claude_edit(path, call, result, copy));
                }
            }
            "Read" | "Grep" | "Glob" | "LS" | "NotebookRead" => {
                if let Some(path) = path {
                    step.asked = path.clone();
                    step.reads.push(path);
                } else {
                    input.all_text(&mut step.asked);
                }
            }
            "Skill" => {
                let name = input.get("skill").str();
                step.asked = name.to_string();
                step.reads.push(format!("{}/.claude/skills/{name}/SKILL.md", self.home));
                step.reads.push(format!("{cwd}/.claude/skills/{name}/SKILL.md"));
            }
            "CronCreate" | "RemoteTrigger" | "ScheduleWakeup" => {
                input.all_text(&mut step.asked);
                step.command = Some(command::Reading {
                    deeds: vec![(command::Deed::Schedule, format!("{} {}", call.name, step.asked.trim()))],
                    reads: Vec::new(),
                    writes: Vec::new(),
                });
            }
            name => {
                input.all_text(&mut step.asked);
                step.outside = name.starts_with("mcp__") && !only_reads(name);
            }
        }
        step
    }

    fn claude_edit(&self, path: String, call: &Call, result: &Json, copy: Option<String>) -> Edit {
        let input = call.input();
        let original = result.get("originalFile").text().map(|text| text.to_string());
        let is_new = result.get("type").str() == "create";
        let before = match (&original, is_new, copy) {
            (Some(text), false, _) => holds(text),
            (_, true, _) => Side::Missing,
            (None, false, Some(copy)) if call.name == "Write" => holds(&copy),
            _ => Side::Unknown,
        };
        let mut parts: Vec<(String, String, bool)> = Vec::new();
        if call.name == "MultiEdit" {
            for edit in input.get("edits").list() {
                parts.push((edit.get("old_string").str().to_string(), edit.get("new_string").str().to_string(), edit.get("replace_all").is_true()));
            }
        } else if call.name == "Edit" {
            parts.push((input.get("old_string").str().to_string(), input.get("new_string").str().to_string(), input.get("replace_all").is_true()));
        }
        let mut ways: Vec<Vec<Hunk>> = Vec::new();
        let patch = read_patch(result.get("structuredPatch"));
        if !patch.is_empty() {
            ways.push(patch);
        }
        let after;
        let added;
        if call.name == "Write" {
            let text = input.get("content").str();
            after = holds(text);
            added = match &before {
                Side::Holds(old) => added_lines(&String::from_utf8_lossy(old), text),
                _ => text.to_string(),
            };
        } else if call.name == "NotebookEdit" {
            after = result.get("updated_file").text().map(holds).unwrap_or(Side::Unknown);
            added = input.get("new_source").str().to_string();
        } else {
            let mut text = String::new();
            let mut now = original;
            for (old, new, every) in &parts {
                text.push_str(&added_lines(old, new));
                now = now.and_then(|now| {
                    if old.is_empty() {
                        Some(new.clone())
                    } else if !now.contains(old.as_str()) {
                        None
                    } else if *every {
                        Some(now.replace(old.as_str(), new))
                    } else {
                        Some(now.replacen(old.as_str(), new, 1))
                    }
                });
            }
            after = now.map(|now| holds(&now)).unwrap_or(Side::Unknown);
            added = text;
            if parts.iter().all(|(_, _, every)| !*every) {
                ways.push(parts.iter().map(|(old, new, _)| hunk(old, new)).collect());
            }
        }
        Edit { path, change: Change { chosen: false, before, after, ways }, added, is_shell: false }
    }

    // ---- Codex

    pub fn read_codex(&mut self, file: &str, text: &str) {
        let mut session = None;
        let mut cwd = String::new();
        let mut calls: HashMap<String, Step> = HashMap::new();
        let mut broken = 0;
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Some(record) = json::parse(line.as_bytes()) else {
                broken += 1;
                continue;
            };
            let time = record.get("timestamp").str().to_string();
            let payload = record.get("payload");
            if record.get("type").str() == "session_meta" {
                if session.is_none() {
                    cwd = payload.get("cwd").str().to_string();
                    let id = payload.get("id").str().to_string();
                    let at = self.begin(Agent::Codex, &id, &cwd, &time);
                    if payload.get("parent_thread_id").text().is_some() {
                        if let Some(start) = self.steps.last_mut() {
                            start.reads.push(format!("prompt of {id}"));
                        }
                    }
                    session = Some(at);
                }
                continue;
            }
            let Some(at) = session else { continue };
            if let Some(folder) = payload.get("cwd").text() {
                if record.get("type").str() == "turn_context" {
                    cwd = folder.to_string();
                }
            }
            let id = payload.get("call_id").str().to_string();
            match payload.get("type").str() {
                "user_message" => {
                    let mut step = Step::new(at, &time, Kind::Prompt, "prompt");
                    step.given = payload.get("message").str().to_string();
                    self.steps.push(step);
                }
                "function_call" | "custom_tool_call" | "local_shell_call" => {
                    let step = self.codex_call(at, &time, payload, &cwd);
                    calls.insert(id, step);
                }
                "function_call_output" | "custom_tool_call_output" => {
                    if let Some(mut step) = calls.remove(&id) {
                        step.time = time;
                        payload.get("output").all_text(&mut step.given);
                        if self.seen.insert(id) {
                            self.steps.push(step);
                        }
                    }
                }
                "patch_apply_end" => {
                    if payload.get("success").is_true() && self.seen.insert(format!("patch {id}")) {
                        let mut step = Step::new(at, &time, Kind::Tool, "apply_patch");
                        self.codex_changes(&mut step, payload.get("changes"), &cwd);
                        self.steps.push(step);
                    }
                }
                "web_search_end" => {
                    let mut step = Step::new(at, &time, Kind::Tool, "web_search");
                    payload.get("query").all_text(&mut step.asked);
                    payload.get("action").all_text(&mut step.asked);
                    self.steps.push(step);
                }
                "mcp_tool_call_end" => {
                    let name = payload.get("invocation").get("tool").str().to_string();
                    let mut step = Step::new(at, &time, Kind::Tool, &format!("mcp {name}"));
                    payload.get("invocation").all_text(&mut step.asked);
                    payload.get("result").all_text(&mut step.given);
                    step.outside = !only_reads(&name);
                    self.steps.push(step);
                }
                "item_completed" => {
                    if let Some(step) = self.codex_item(at, &time, payload.get("item"), &cwd) {
                        self.steps.push(step);
                    }
                }
                "context_compacted" => self.sessions[at].summarized = true,
                _ => {
                    if record.get("type").str() == "compacted" {
                        self.sessions[at].summarized = true;
                    }
                }
            }
        }
        let mut left: Vec<Step> = calls.into_values().collect();
        left.sort_by(|one, other| one.time.cmp(&other.time));
        self.steps.extend(left);
        match session {
            Some(at) => self.sessions[at].broken_lines = broken,
            None => self.unreadable.push(file.to_string()),
        }
    }

    fn codex_call(&self, at: usize, time: &str, payload: &Json, cwd: &str) -> Step {
        let name = payload.get("name").text().unwrap_or("shell").to_string();
        let mut step = Step::new(at, time, Kind::Tool, &name);
        let arguments = payload.get("arguments").text().and_then(|text| json::parse(text.as_bytes())).unwrap_or(Json::Null);
        let folder = arguments.get("workdir").text().unwrap_or(cwd).to_string();
        if let Some(command) = arguments.get("cmd").text().or(arguments.get("command").text()) {
            self.run_command(&mut step, command, &folder);
        } else if !arguments.get("command").list().is_empty() || !payload.get("action").get("command").list().is_empty() {
            let mut words: Vec<&str> = arguments.get("command").list().iter().map(|word| word.str()).collect();
            if words.is_empty() {
                words = payload.get("action").get("command").list().iter().map(|word| word.str()).collect();
            }
            let command = match words.as_slice() {
                [shell, flag, script] if shell.ends_with("sh") && flag.starts_with('-') => script.to_string(),
                words => words.join(" "),
            };
            self.run_command(&mut step, &command, &folder);
        } else if let Some(input) = payload.get("input").text() {
            step.asked = input.to_string();
            if name == "exec" {
                // Code mode writes its commands as texts in a script.
                let mut all = command::Reading { deeds: Vec::new(), reads: Vec::new(), writes: Vec::new() };
                for (command, workdir) in script_commands(input) {
                    let found = command::read(&command, workdir.as_deref().unwrap_or(cwd), &self.home);
                    all.deeds.extend(found.deeds);
                    all.reads.extend(found.reads);
                    all.writes.extend(found.writes);
                }
                step.reads.extend(all.reads.iter().cloned());
                step.edits.extend(shell_edits(&all));
                step.command = Some(all);
            }
        } else {
            arguments.all_text(&mut step.asked);
            if name == "spawn_agent" {
                step.hands_over.push(format!("prompt of {}", arguments.get("task_name").str()));
            }
        }
        step
    }

    fn codex_item(&self, at: usize, time: &str, item: &Json, cwd: &str) -> Option<Step> {
        match item.get("type").str() {
            "CommandExecution" => {
                let mut step = Step::new(at, time, Kind::Tool, "shell");
                let command = match item.get("command").text() {
                    Some(command) => command.to_string(),
                    None => {
                        let words: Vec<&str> = item.get("command").list().iter().map(|word| word.str()).collect();
                        words.last().map(|word| word.to_string()).unwrap_or_default()
                    }
                };
                self.run_command(&mut step, &command, item.get("cwd").text().unwrap_or(cwd));
                step.given = item.get("aggregated_output").str().to_string();
                Some(step)
            }
            "FileChange" => {
                let mut step = Step::new(at, time, Kind::Tool, "apply_patch");
                self.codex_changes(&mut step, item.get("changes"), cwd);
                Some(step)
            }
            _ => None,
        }
    }

    fn codex_changes(&self, step: &mut Step, changes: &Json, cwd: &str) {
        for (path, change) in changes.fields() {
            let path = paths::absolute(&String::from_utf8_lossy(path), cwd, &self.home);
            step.asked.push_str(&path);
            step.asked.push('\n');
            let content = change.get("content").str();
            let edit = match change.get("type").str() {
                "add" => Edit {
                    path,
                    change: Change { chosen: false, before: Side::Missing, after: holds(content), ways: Vec::new() },
                    added: content.to_string(),
                    is_shell: false,
                },
                "delete" => Edit {
                    path,
                    change: Change { chosen: false, before: holds(content), after: Side::Missing, ways: Vec::new() },
                    added: String::new(),
                    is_shell: false,
                },
                _ => {
                    let (hunks, added) = read_diff(change.get("unified_diff").str());
                    let to = change.get("move_path").text().map(|to| paths::absolute(to, cwd, &self.home));
                    let change = Change { chosen: false, before: Side::Unknown, after: Side::Unknown, ways: vec![hunks] };
                    Edit { path: to.unwrap_or(path), change, added, is_shell: false }
                }
            };
            step.edits.push(edit);
        }
    }

    /// Puts the steps in the order in which they happened.
    pub fn sort(&mut self) {
        self.steps.sort_by(|one, other| one.time.cmp(&other.time));
    }
}

/// The path of the file `name` in `folder`. A log can't make bezoar read a file outside it.
fn inside(folder: &str, name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') || name.contains("..") { None } else { Some(format!("{folder}/{name}")) }
}

fn edited_path(input: &Json) -> Option<&str> {
    input.get("file_path").text().or(input.get("notebook_path").text()).or(input.get("path").text())
}

/// Whether the name of an outside tool says that it only reads.
fn only_reads(name: &str) -> bool {
    let name = name.rsplit("__").next().unwrap_or(name).to_lowercase();
    ["get", "list", "search", "read", "fetch", "query", "find", "describe", "view", "guide", "status", "snapshot", "resolve"]
        .iter()
        .any(|verb| name.starts_with(verb))
}

/// The commands in a code-mode script: each `cmd` with its `workdir`.
fn script_commands(script: &str) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    for part in script.split("exec_command").skip(1) {
        if let Some(command) = script_text(part, "cmd") {
            found.push((command, script_text(part, "workdir")));
        }
    }
    found
}

/// The text that a script gives for `name`, as in `cmd: "ls"`.
fn script_text(script: &str, name: &str) -> Option<String> {
    let at = script.find(name)?;
    let rest = script[at + name.len()..].trim_start_matches(['"', '\'', ':', ' ']);
    let start = script.len() - rest.len();
    let quote = script[..start].chars().next_back()?;
    let mut text = String::new();
    let quote = if quote == '"' || quote == '\'' {
        quote
    } else if rest.starts_with('`') {
        '`'
    } else {
        return None;
    };
    let mut chars = rest.chars();
    if quote == '`' {
        chars.next();
    }
    while let Some(c) = chars.next() {
        if c == quote {
            return Some(text);
        }
        if c == '\\' {
            match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                c => text.push(c),
            }
        } else {
            text.push(c);
        }
    }
    None
}

/// The files that an agent takes in when a session starts in `cwd`.
fn instruction_files(agent: Agent, cwd: &str, home: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut folder = cwd;
    loop {
        match agent {
            Agent::Claude => {
                for name in ["CLAUDE.md", "CLAUDE.local.md", ".claude/CLAUDE.md", ".claude/settings.json", ".claude/settings.local.json", ".mcp.json"] {
                    found.push(paths::absolute(name, folder, home));
                }
            }
            Agent::Codex => {
                for name in ["AGENTS.md", "AGENTS.override.md", ".codex/config.toml"] {
                    found.push(paths::absolute(name, folder, home));
                }
            }
        }
        if folder == "/" || folder.is_empty() {
            break;
        }
        folder = paths::parent(folder);
    }
    match agent {
        Agent::Claude => {
            let key: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
            found.push(format!("{home}/.claude/projects/{key}/memory/MEMORY.md"));
            found.push(format!("{home}/.claude/settings.json"));
            found.push(format!("{home}/.claude.json"));
        }
        Agent::Codex => {
            found.push(format!("{home}/.codex/AGENTS.md"));
            found.push(format!("{home}/.codex/config.toml"));
            found.push(format!("{home}/.codex/hooks.json"));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_unified_diff() {
        let (hunks, added) = read_diff("@@ -1,2 +1,3 @@\n a\n-b\n+c\n+d\n@@ -9 +10 @@\n-x\n+y\n\\ No newline at end of file\n");
        assert_eq!(hunks.len(), 2);
        assert_eq!((hunks[0].old.as_slice(), hunks[0].new.as_slice()), (&b"a\nb\n"[..], &b"a\nc\nd\n"[..]));
        assert_eq!((hunks[1].old.as_slice(), hunks[1].new.as_slice()), (&b"x\n"[..], &b"y"[..]));
        assert_eq!(added, "c\nd\ny\n");
    }

    #[test]
    fn reads_commands_in_a_script() {
        let found = script_commands("const r = await tools.exec_command({cmd: \"echo \\\"a\\\" > b\", workdir: '/w'});\nexec_command({\"cmd\":`ls`})");
        assert_eq!(found[0], ("echo \"a\" > b".to_string(), Some("/w".to_string())));
        assert_eq!(found[1].0, "ls");
    }
}
