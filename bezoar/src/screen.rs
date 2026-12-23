//! What the user sees. Text from logs and files may be hostile, so all of it goes through `visible`.

pub struct Screen {
    pub color: bool,
    pub width: usize,
}

const INVISIBLE: &[(u32, u32)] = &[
    (0x00ad, 0x00ad), (0x034f, 0x034f), (0x061c, 0x061c), (0x115f, 0x1160), (0x17b4, 0x17b5), (0x180b, 0x180f),
    (0x200b, 0x200f), (0x2028, 0x202e), (0x2060, 0x206f), (0x2800, 0x2800), (0x3164, 0x3164), (0xe000, 0xf8ff),
    (0xfe00, 0xfe0f), (0xfeff, 0xfeff), (0xffa0, 0xffa0), (0xfff0, 0xfffb), (0xe0000, 0xe0fff),
];

/// The text with every control and invisible character written out, so that it can't hide or move the cursor.
pub fn visible(text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        let code = c as u32;
        if c == '\t' {
            shown.push_str("  ");
        } else if c.is_control() || INVISIBLE.iter().any(|(from, to)| (*from..=*to).contains(&code)) {
            shown.push_str(&format!("<U+{code:04X}>"));
        } else {
            shown.push(c);
        }
    }
    shown
}

/// The text on one line of at most `width` characters.
pub fn one_line(text: &str, width: usize) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        if line.len() > width * 4 {
            break;
        }
    }
    let line = visible(&line);
    if line.chars().count() <= width {
        return line;
    }
    let mut cut: String = line.chars().take(width.saturating_sub(3)).collect();
    cut.push_str("...");
    cut
}

impl Screen {
    fn paint(&self, code: &str, text: &str) -> String {
        if self.color { format!("\u{1b}[{code}m{text}\u{1b}[0m") } else { text.to_string() }
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }

    pub fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    /// A heading, and what it means.
    pub fn section(&self, title: &str, note: &str) {
        println!();
        println!("{}", self.bold(title));
        if !note.is_empty() {
            for line in wrap(note, self.width) {
                println!("{}", self.dim(&line));
            }
        }
        println!();
    }

    pub fn paragraph(&self, text: &str) {
        for line in wrap(text, self.width) {
            println!("{line}");
        }
    }

    /// Commands to run next, each with what it does. A command isn't wrapped, so that it can be copied.
    pub fn next(&self, commands: &[(String, &str)]) {
        println!();
        println!("{}", self.bold("NEXT"));
        for (command, does) in commands {
            println!();
            println!("  {command}");
            for line in wrap(does, self.width.saturating_sub(6)) {
                println!("      {}", self.dim(&line));
            }
        }
    }

    /// Dim text below an item, wrapped below itself.
    pub fn note(&self, text: &str) {
        for line in wrap(&visible(text), self.width.saturating_sub(19)) {
            println!("{:19}{}", "", self.dim(&line));
        }
    }

    /// `label` in a column of its own, and then the text, wrapped below itself.
    pub fn field(&self, label: &str, text: &str) {
        for (n, line) in wrap(text, self.width.saturating_sub(13)).iter().enumerate() {
            let label = if n == 0 { label } else { "" };
            println!("{}  {line}", self.dim(&format!("{label:<11}")));
        }
    }

    /// The lines that differ, with two lines around them. It shows at most `limit` lines.
    pub fn diff(&self, old: &[u8], new: &[u8], limit: usize) {
        let old = String::from_utf8_lossy(old).into_owned();
        let new = String::from_utf8_lossy(new).into_owned();
        let lines = compare(&old, &new);
        for (sign, line) in lines.iter().take(limit) {
            let text = one_width(line, self.width.saturating_sub(8));
            match sign {
                '+' => println!("      {}", self.green(&format!("+ {text}"))),
                '-' => println!("      {}", self.red(&format!("- {text}"))),
                '~' => println!("      {}", self.dim("  ...")),
                _ => println!("      {}", self.dim(&format!("  {text}"))),
            }
        }
        if lines.len() > limit {
            println!("      {}", self.dim(&format!("  {} more lines", lines.len() - limit)));
        }
    }
}

fn one_width(line: &str, width: usize) -> String {
    let line = visible(line);
    if line.chars().count() <= width { line } else { line.chars().take(width.saturating_sub(3)).collect::<String>() + "..." }
}

pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(line);
            line = String::new();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    lines
}

/// More pairs of lines than this aren't compared one by one.
const MAX_PAIRS: usize = 4_000_000;

/// A diff by lines: `+`, `-`, a blank for a line in both, and `~` where some of those are left out.
fn compare(old: &str, new: &str) -> Vec<(char, String)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0;
    while end < a.len() - start && end < b.len() - start && a[a.len() - 1 - end] == b[b.len() - 1 - end] {
        end += 1;
    }
    let (x, y) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut all: Vec<(char, String)> = a[..start].iter().map(|line| (' ', line.to_string())).collect();
    if x.len() * y.len() > MAX_PAIRS {
        all.extend(x.iter().map(|line| ('-', line.to_string())));
        all.extend(y.iter().map(|line| ('+', line.to_string())));
    } else {
        // `best[i][j]` is how many lines the ends of both sides have in common, from `i` and `j`.
        let wide = y.len() + 1;
        let mut best = vec![0u32; (x.len() + 1) * wide];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                best[i * wide + j] = if x[i] == y[j] {
                    best[(i + 1) * wide + j + 1] + 1
                } else {
                    best[(i + 1) * wide + j].max(best[i * wide + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            if i < x.len() && j < y.len() && x[i] == y[j] {
                all.push((' ', x[i].to_string()));
                i += 1;
                j += 1;
            } else if j == y.len() || (i < x.len() && best[(i + 1) * wide + j] >= best[i * wide + j + 1]) {
                all.push(('-', x[i].to_string()));
                i += 1;
            } else {
                all.push(('+', y[j].to_string()));
                j += 1;
            }
        }
    }
    all.extend(a[a.len() - end..].iter().map(|line| (' ', line.to_string())));

    let mut shown = Vec::new();
    let mut skipped = false;
    for n in 0..all.len() {
        let from = n.saturating_sub(2);
        let to = (n + 3).min(all.len());
        if all[from..to].iter().any(|(sign, _)| *sign != ' ') {
            if skipped {
                shown.push(('~', String::new()));
            }
            shown.push(all[n].clone());
            skipped = false;
        } else {
            skipped = true;
        }
    }
    if shown.is_empty() && old != new {
        shown.push(('~', String::new()));
    }
    shown
}

pub fn count(number: usize, thing: &str) -> String {
    if number == 1 { format!("1 {thing}") } else { format!("{number} {thing}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_text_is_written_out() {
        assert_eq!(visible("a\u{1b}[2Jb\u{202e}c\r"), "a<U+001B>[2Jb<U+202E>c<U+000D>");
    }

    #[test]
    fn a_diff_shows_only_what_changed() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let new = "1\n2\n3\n4\nfive\n6\n7\n8\n";
        let text: Vec<String> = compare(old, new).iter().map(|(sign, line)| format!("{sign}{line}")).collect();
        assert_eq!(text, ["~", " 3", " 4", "-5", "+five", " 6", " 7"]);
    }
}
