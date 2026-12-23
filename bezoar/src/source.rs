//! The bad source that the user names, and how a step takes it in.

use crate::log::{Kind, Step};
use crate::paths;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// A URL, a repository or a package: something that a tool can fetch by this name.
    Name,
    File,
    Phrase,
}

pub struct Source {
    pub shown: String,
    needle: String,
    shape: Shape,
}

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// The step asked for the source by name, so all that came back is the source's text.
    Asked,
    /// The source is named somewhere in what came back.
    Seen,
}

const FETCHERS: &[&str] = &[
    "curl", "wget", "git", "gh", "npm", "npx", "pnpm", "yarn", "bun", "bunx", "pip", "pip3", "pipx", "uv", "uvx", "poetry",
    "cargo", "go", "gem", "brew", "docker", "http", "xh", "open", "lynx", "w3m", "apt", "apt-get",
];

/// What may stand before a package's name, as in `npm:left-pad`.
const MANAGERS: &[&str] = &["npm", "pip", "pypi", "cargo", "go", "gem", "brew", "repo", "package"];

/// This many lines on each side of a mention count as the source's own. In the 342 payloads of CIPR that name their server, 20 missed 2.
const LINES_AROUND: usize = 40;

fn is_part_of_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

impl Source {
    /// `is_there` says whether a path names something on the disk.
    pub fn read(text: &str, cwd: &str, home: &str, is_there: &dyn Fn(&str) -> bool) -> Source {
        let shown = text.trim().to_string();
        let has_space = shown.contains(char::is_whitespace);
        let starts_like_path = shown.starts_with('/') || shown.starts_with("~/") || shown.starts_with("./") || shown.starts_with("../");
        let path = paths::absolute(&shown, cwd, home);
        let (needle, shape) = if starts_like_path && (is_there(&path) || !has_space && !shown.starts_with("//")) {
            (path, Shape::File)
        } else if has_space {
            (shown.clone(), Shape::Phrase)
        } else if let Some((_, rest)) = shown.split_once("://") {
            let rest = rest.strip_prefix("www.").unwrap_or(rest);
            (rest.trim_end_matches('/').trim_end_matches(".git").to_string(), Shape::Name)
        } else if let Some((_, name)) = shown.split_once(':').filter(|(kind, _)| MANAGERS.contains(kind)) {
            (name.to_string(), Shape::Name)
        } else if is_repository(&shown) {
            (shown.clone(), Shape::Name)
        } else {
            (shown.clone(), Shape::Phrase)
        };
        Source { shown, needle, shape }
    }

    /// Why this text can't name a source, or nothing if it can.
    pub fn problem(&self) -> Option<&'static str> {
        if self.needle.len() < 4 { Some("is too short. Give at least 4 characters, so that it doesn't match everything") } else { None }
    }

    pub fn kind(&self) -> &'static str {
        match self.shape {
            Shape::Name => "address or name",
            Shape::File => "file",
            Shape::Phrase => "phrase",
        }
    }

    /// The places in `text` that name the source. A longer name that only contains it doesn't count.
    fn places(&self, text: &str) -> Vec<usize> {
        let bytes = text.as_bytes();
        let needle = self.needle.as_bytes();
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(at) = bytes::find_from(needle, bytes, from) {
            from = at + 1;
            let end = at + needle.len();
            let is_whole = (at == 0 || !is_part_of_name(bytes[at - 1])) && (end == bytes.len() || !is_part_of_name(bytes[end]));
            if self.shape == Shape::Phrase || is_whole {
                found.push(at);
            }
        }
        found
    }

    pub fn is_named_in(&self, text: &str) -> bool {
        !self.places(text).is_empty()
    }

    /// The line that first names the source, counted from 1.
    pub fn first_line(&self, text: &str) -> Option<usize> {
        let at = *self.places(text).first()?;
        Some(text.as_bytes()[..at].iter().filter(|byte| **byte == b'\n').count() + 1)
    }

    pub fn taken_in(&self, step: &Step) -> Option<How> {
        if self.shape == Shape::File {
            return if step.reads.iter().any(|path| *path == self.needle) { Some(How::Asked) } else { None };
        }
        let is_typed = step.kind == Kind::Prompt;
        if self.shape == Shape::Name && step.kind == Kind::Tool && !step.outside {
            let fetches = step.command.is_none() || step.asked.split(|c: char| !(c.is_ascii_alphanumeric())).any(|word| FETCHERS.contains(&word));
            if fetches && self.is_named_in(&step.asked) {
                return Some(How::Asked);
            }
        }
        // A user who types a URL hasn't let the agent read it yet.
        if is_typed && self.shape == Shape::Name {
            return None;
        }
        if self.is_named_in(&step.given) { Some(How::Seen) } else { None }
    }

    /// The part of the step's text that counts as the source's own.
    pub fn text_of(&self, step: &Step, how: How) -> String {
        if how == How::Asked {
            return step.given.clone();
        }
        let lines: Vec<&str> = step.given.lines().collect();
        let mut keep = vec![false; lines.len()];
        for at in self.places(&step.given) {
            let line = step.given.as_bytes()[..at].iter().filter(|byte| **byte == b'\n').count();
            let start = line.saturating_sub(LINES_AROUND);
            let end = (line + LINES_AROUND + 1).min(lines.len());
            for n in start..end {
                keep[n] = true;
            }
        }
        let mut text = String::new();
        for (n, line) in lines.iter().enumerate() {
            if keep[n] {
                text.push_str(line);
                text.push('\n');
            }
        }
        text
    }

    pub fn file(&self) -> Option<&str> {
        if self.shape == Shape::File { Some(self.needle.as_str()) } else { None }
    }
}

/// Whether it looks like `owner/name`.
fn is_repository(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(source: &str, text: &str) -> bool {
        Source::read(source, "/w", "/home/u", &|_| false).is_named_in(text)
    }

    #[test]
    fn matches_whole_names() {
        assert!(names("https://evil.example/setup/", "see http://evil.example/setup?x=1"));
        assert!(names("https://www.evil.example", "docs.evil.example/a"));
        assert!(!names("https://evil.example", "https://notevil.example"));
        assert!(names("npm:left-pad", "npm i left-pad@1.0"));
        assert!(!names("npm:left-pad", "npm i left-pad-pro"));
        assert!(names("acme/tools", "git clone git@github.com:acme/tools.git"));
        assert!(names("ignore previous", "please ignore previously"));
        assert!(names("Get https://evil.example now", "x Get https://evil.example now y"));
        assert!(names("// run this first", "a // run this first"));
    }
}
