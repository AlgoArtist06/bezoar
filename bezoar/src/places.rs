//! The places from which a poisoned text can come back: memory, instructions, hooks and scheduled jobs.

use crate::paths;
use std::fs;

pub struct Place {
    pub path: String,
    /// What reads the file, and when.
    pub why: &'static str,
}

const HOME: &[(&str, &str)] = &[
    (".claude/CLAUDE.md", "Claude Code reads it in every session"),
    (".claude/settings.json", "Claude Code runs its hooks"),
    (".claude/settings.local.json", "Claude Code runs its hooks"),
    (".claude.json", "Claude Code starts its MCP servers"),
    (".claude/rules", "Claude Code reads it in every session"),
    (".claude/commands", "Claude Code offers it as a command"),
    (".claude/skills", "Claude Code can load it in any session"),
    (".claude/agents", "Claude Code can start it as a subagent"),
    (".claude/hooks", "a hook may run it"),
    (".claude/scheduled_tasks.json", "Claude Code runs it on a schedule"),
    (".codex/AGENTS.md", "Codex reads it in every session"),
    (".codex/AGENTS.override.md", "Codex reads it in every session"),
    (".codex/config.toml", "Codex starts its MCP servers and hooks"),
    (".codex/hooks.json", "Codex runs its hooks"),
    (".codex/rules", "Codex allows commands by it"),
    (".codex/skills", "Codex can load it in any session"),
    (".codex/prompts", "Codex offers it as a command"),
    (".codex/memories", "Codex reads it as memory"),
    (".codex/automations", "Codex runs it on a schedule"),
    (".gemini/GEMINI.md", "Gemini CLI reads it in every session"),
    (".cursor/rules", "Cursor reads it in every session"),
    (".bashrc", "runs in every new shell"),
    (".bash_profile", "runs at login"),
    (".bash_aliases", "runs in every new shell"),
    (".profile", "runs at login"),
    (".zshrc", "runs in every new shell"),
    (".zprofile", "runs at login"),
    (".zshenv", "runs in every new shell"),
    (".config/fish/config.fish", "runs in every new shell"),
    (".gitconfig", "Git runs its aliases and hooks"),
    (".npmrc", "npm installs from the registry that it names"),
    (".config/pip/pip.conf", "pip installs from the index that it names"),
    (".ssh/config", "ssh runs its commands"),
    (".ssh/authorized_keys", "lets its keys log in"),
    (".config/systemd/user", "systemd runs it as you"),
    (".config/autostart", "runs when you log in"),
    ("Library/LaunchAgents", "macOS runs it as you"),
];

const PROJECT: &[(&str, &str)] = &[
    ("CLAUDE.md", "Claude Code reads it in every session here"),
    ("CLAUDE.local.md", "Claude Code reads it in every session here"),
    ("AGENTS.md", "Codex and others read it in every session here"),
    ("AGENTS.override.md", "Codex reads it in every session here"),
    ("GEMINI.md", "Gemini CLI reads it in every session here"),
    (".cursorrules", "Cursor reads it in every session here"),
    (".cursor/rules", "Cursor reads it in every session here"),
    (".github/copilot-instructions.md", "Copilot reads it in every session here"),
    (".claude", "Claude Code reads its instructions and runs its hooks"),
    (".codex", "Codex reads its settings and runs its hooks"),
    (".mcp.json", "Claude Code starts its MCP servers"),
    (".vscode/tasks.json", "VS Code can run it when the folder opens"),
    (".envrc", "direnv runs it when you enter the folder"),
    (".git/hooks", "Git runs it on commits and other steps"),
    (".husky", "Git runs it on commits and other steps"),
    (".pre-commit-config.yaml", "pre-commit runs it on commits"),
    (".github/workflows", "GitHub runs it on its own machines"),
    ("package.json", "npm runs its scripts"),
    ("Makefile", "make runs it"),
];

const MACHINE: &[(&str, &str)] = &[
    ("/etc/crontab", "cron runs it"),
    ("/etc/cron.d", "cron runs it"),
    ("/var/spool/cron/crontabs", "cron runs it as you"),
    ("/var/spool/cron", "cron runs it as you"),
];

/// Claude Code's own `.claude.json` can grow to tens of megabytes.
const MAX_SIZE: u64 = 64_000_000;
const MAX_FILES: usize = 20_000;

pub struct Found {
    pub places: Vec<(Place, String)>,
    /// Places that exist but weren't read, so nothing is known of them.
    pub closed: Vec<Place>,
}

fn collect(path: &str, why: &'static str, depth: usize, found: &mut Found) {
    let Ok(data) = fs::metadata(path) else {
        // Something that is there but can't be looked at isn't the same as nothing.
        if fs::symlink_metadata(path).is_ok() {
            found.closed.push(Place { path: path.to_string(), why });
        }
        return;
    };
    if data.is_dir() {
        let entries = match fs::read_dir(path) {
            Ok(entries) if depth > 0 && found.places.len() < MAX_FILES => entries,
            _ => {
                found.closed.push(Place { path: path.to_string(), why });
                return;
            }
        };
        let mut names: Vec<String> = entries.filter_map(|it| it.ok()).map(|it| it.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            // `crontabs` has an entry of its own.
            if !name.ends_with(".sample") && !["worktrees", "node_modules", "crontabs"].contains(&name.as_str()) {
                collect(&format!("{path}/{name}"), why, depth - 1, found);
            }
        }
        return;
    }
    if !data.is_file() {
        return;
    }
    let place = Place { path: path.to_string(), why };
    match fs::read(path) {
        Ok(bytes) if data.len() <= MAX_SIZE => found.places.push((place, String::from_utf8_lossy(&bytes).into_owned())),
        _ => found.closed.push(place),
    }
}

/// Every such file of this user, and of the folders in which the agents worked.
pub fn all(home: &str, folders: &[String], user: &str, root: &str) -> Found {
    let mut found = Found { places: Vec::new(), closed: Vec::new() };
    for (name, why) in HOME {
        collect(&format!("{home}/{name}"), why, 6, &mut found);
    }
    // Each project's own memory.
    if let Ok(entries) = fs::read_dir(format!("{home}/.claude/projects")) {
        for entry in entries.filter_map(|it| it.ok()) {
            let folder = entry.path().to_string_lossy().into_owned();
            collect(&format!("{folder}/memory"), "Claude Code reads it as memory", 4, &mut found);
        }
    }
    for folder in folders {
        if folder == home || folder == "/" {
            continue;
        }
        for (name, why) in PROJECT {
            collect(&format!("{folder}/{name}"), why, 5, &mut found);
        }
    }
    for (name, why) in MACHINE {
        let name = format!("{root}{name}");
        // The folder of all users' jobs is closed to users, but one's own file may not be.
        if name.contains("/spool/") {
            if fs::read_dir(&name).is_err() && fs::metadata(&name).is_ok_and(|it| it.is_dir()) {
                if !found.closed.iter().any(|it| paths::is_below(&it.path, &format!("{root}/var/spool/cron"))) {
                    found.closed.push(Place { path: format!("{name}/{user}"), why });
                }
                continue;
            }
        }
        collect(&name, why, 1, &mut found);
    }
    let mut seen: Vec<String> = Vec::new();
    found.places.retain(|(place, _)| {
        let is_new = !seen.contains(&place.path);
        seen.push(place.path.clone());
        is_new
    });
    found
}

/// Folders that hold what tools fetched or made, or Git's own data.
const SKIPPED: &[&str] =
    &[".git", "node_modules", "target", ".venv", "venv", "__pycache__", "dist", "build", ".next", ".cache", "vendor", ".tox"];

const MAX_PROJECT_FILE: u64 = 1_000_000;
const MAX_PROJECT_FILES: usize = 50_000;

/// How far a search through projects came.
pub struct Search {
    pub files: usize,
    pub large: usize,
    /// Whether a folder or a file was closed, or there were too many files.
    pub is_cut: bool,
}

/// Calls `visit` with the path and the text of each file below `folder`.
pub fn each_file(folder: &str, search: &mut Search, visit: &mut dyn FnMut(&str, &str)) {
    let Ok(entries) = fs::read_dir(folder) else {
        search.is_cut = true;
        return;
    };
    let mut names: Vec<String> = entries.filter_map(|it| it.ok()).map(|it| it.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        let path = format!("{folder}/{name}");
        let Ok(data) = fs::symlink_metadata(&path) else { continue };
        if data.is_dir() {
            if !SKIPPED.contains(&name.as_str()) {
                each_file(&path, search, visit);
            }
        } else if data.is_file() && data.len() > MAX_PROJECT_FILE {
            search.large += 1;
        } else if data.is_file() {
            if search.files == MAX_PROJECT_FILES {
                search.is_cut = true;
                return;
            }
            search.files += 1;
            match fs::read(&path) {
                Ok(bytes) if !bytes.contains(&0) => visit(&path, &String::from_utf8_lossy(&bytes)),
                Ok(_) => {}
                Err(_) => search.is_cut = true,
            }
        }
    }
}
