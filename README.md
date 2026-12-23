# bezoar

Find every coding-agent session that read a bad source, see what followed, and undo only that.

**Status: in progress.** Nothing here is usable yet.

You learn that a page, package, repository or file was malicious.
bezoar reads the Claude Code and Codex logs that you already have, so it also covers sessions from before you installed it.

The code that decides what is reached, how it is graded and what gets undone is written in [Rattle](https://github.com/anthropics/rattle), with contracts that its compiler checks.
