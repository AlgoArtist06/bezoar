#!/usr/bin/env python3
"""Plants one bug at a time in the proved code and checks that the prover refuses it: dev/plant.py [CRATE]

A contract that is too weak would let a bug pass. Each file is put back afterwards, also after an error."""

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# The crate, what the bug does, and the text that makes it.
BUGS = [
    ("bytes", "the search never looks at the last place", "while at <= last {", "while at < last {"),
    ("bytes", "a text that stands twice counts as standing once", "match find_from(needle, text, first + 1) {", "match find_from(needle, text, first + 2) {"),
    ("bytes", "a name matches inside a longer one", "if !follows_name && !leads_name {", "if !follows_name || !leads_name {"),
    ("bytes", "the last shared fragment is missed", "while i < one.len() && one.len() - i >= size {", "while i < one.len() && one.len() - i > size {"),
    ("bytes", "a row of dashes counts as evidence", "count >= TELLING", "count >= 1"),
    ("bytes", "the index leaves out the first place", "let mut at = 0;\n        while at < text.len()", "let mut at = 1;\n        while at < text.len()"),
    ("trace", "a reached event isn't followed any further", "if cause.is_some() {", "if !cause.is_some() {"),
    ("trace", "sessions are mixed up", "if events[j].session == events[i].session {", "if events[j].session != events[i].session {"),
    ("trace", "the first hit is skipped", "let mut k = 0;\n    while k < hits.len()", "let mut k = 1;\n    while k < hits.len()"),
    ("trace", "a direct read of the source is ignored", "if events[i].direct { Some(Cause::Source) }", "if !events[i].direct { Some(Cause::Source) }"),
    ("undo", "the poisoned text stays beside the old one", "push_piece(&mut result, file, at + written.len(), file.len());", "push_piece(&mut result, file, at, file.len());"),
    ("undo", "a later edit in front of the change is lost", "push_piece(&mut result, file, 0, at);", "push_piece(&mut result, file, 0, 0);"),
    ("undo", "changes that weren't chosen are taken back", "if !change.chosen {", "if change.chosen {"),
    ("undo", "a conflict is reported as a clean undo", "    (Some(now), Outcome::Conflict)\n}", "    (Some(now), Outcome::TakenOut)\n}"),
    ("undo", "a restore overwrites a file that was edited since", "    } else {\n        Step::Refuse\n    }", "    } else {\n        Step::PutBack\n    }"),
    ("plan", "a reached item that can't be undone vanishes from the report", "            } else {\n                report.push(i);\n            }", "            }"),
    ("plan", "an item is undone although nobody chose it", "items[i].chosen && items[i].undoable", "items[i].chosen || items[i].undoable"),
    ("plan", "an item is called copied without a shared fragment", "None => (Grade::Afterwards, None),", "None => (Grade::Copied, None),"),
    ("plan", "a short text counts as evidence", "pub const SHORTEST: usize = 12;", "pub const SHORTEST: usize = 13;"),
    ("json", "a line feed is read as a carriage return", "b'n' => return Some(0x0a),", "b'n' => return Some(0x0d),"),
    ("json", "a hexadecimal letter is off by one", "return Some((byte - b'a') as u32 + 10);", "return Some((byte - b'a') as u32 + 9);"),
    ("json", "a number may start with a zero", "    if let [b'0', rest @ ..] = text {\n        return Some(rest);\n    }\n    digits(text)", "    digits(text)"),
    ("json", "a control character is allowed in a string", "0..=0x1f => return None,", "0..=0x1e => return None,"),
    ("json", "text after the value is ignored", "if rest.is_empty() { Some(value) } else { None }", "if rest.is_empty() { Some(value) } else { Some(value) }"),
    ("json", "a pair of surrogates gives the wrong character", "(first - 0xd800) * 0x400", "(first - 0xd800) * 0x200"),
    ("json", "an escaped slash is refused", "        b'/' => return Some(0x2f),\n", ""),
    ("json", "a tab isn't taken for a blank", "b' ' | b'\\t' | b'\\n' | b'\\r')", "b' ' | b'\\n' | b'\\r')"),
    ("json", "a number with a capital E is refused", "[b'e' | b'E', power @ ..]", "[b'e', power @ ..]"),
    ("json", "an exponent with a plus sign is refused", "[b'+' | b'-', rest @ ..] = power", "[b'-', rest @ ..] = power"),
    ("json", "a lone surrogate is refused", "        return Some((0xfffd, rest));", "        return None;"),
    ("json", "an empty list is refused", "    if let [b']', rest @ ..] = space(text) {\n        return Some((items, rest));", "    if let [b']', ..] = space(text) {\n        return None;"),
    ("json", "a value is refused one level too early", "    if depth == 0 {", "    if depth <= 1 {"),
    ("json", "every number is refused", "    let rest = number(text)?;\n    Some((Json::Number(before(text, rest)), rest))", "    let _rest = number(text)?;\n    None"),
    ("json", "nothing is ever read", "if rest.is_empty() { Some(value) } else { None }", "if rest.is_empty() { None } else { None }"),
]  # fmt: skip


def proves(crate: str) -> bool:
    run = subprocess.run([str(ROOT / "dev/prove.sh"), crate], capture_output=True, text=True, timeout=300)
    text = run.stdout + run.stderr
    if "passes its trial" in text:
        return True
    if "error" not in text:
        sys.exit(f"the prover didn't answer for {crate}:\n{text[-800:]}")
    if "goals" not in text and "goal" not in text and "proofs/" not in text:
        sys.exit(f"{crate} was refused for another reason than a proof:\n{text[:800]}")
    return False


def main() -> None:
    chosen = [bug for bug in BUGS if len(sys.argv) < 2 or bug[0] == sys.argv[1]]
    for crate in sorted({bug[0] for bug in chosen}):
        if not proves(crate):
            sys.exit(f"{crate} doesn't prove even without a bug")
    missed = 0
    for crate, what, old, new in chosen:
        path = ROOT / crate / "src/lib.rt"
        text = path.read_text()
        assert text.count(old) == 1, f"{crate}: {old!r} stands {text.count(old)} times"
        try:
            path.write_text(text.replace(old, new))
            refused = not proves(crate)
        finally:
            path.write_text(text)
        missed += not refused
        print(f"{'refused' if refused else 'ACCEPTED'}  {crate}: {what}", flush=True)
    print(f"{len(chosen)} bugs, {len(chosen) - missed} refused")
    sys.exit(missed > 0)


if __name__ == "__main__":
    main()
