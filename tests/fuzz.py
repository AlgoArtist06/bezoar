#!/usr/bin/env python3
"""Breaks the logs of the made-up home in random ways and checks that bezoar never crashes, never hangs,
and never changes a file without --yes: tests/fuzz.py [BINARY] [SECONDS]"""

import concurrent.futures
import json
import os
import pathlib
import random
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from world import EVIL, poisoned

ODD = ["", " ", "\0", "\n", "'", '"', "\\", "$(", "<<EOF", "<<", ">", ">>", "|", "&", ";", "..", "/", "~/", "://", "é", "\u202e", "\ud83d",
       "a" * 3000, "<task-id>", "agent-", "prompt of ", "answer of ", "@@", "-", "+", "\\ No newline"]  # fmt: skip


def broken(value, luck: random.Random, rate: float):
    """The same value with some parts replaced, dropped, repeated or cut."""
    if luck.random() < rate:
        return luck.choice([None, True, 0, -1.5, [], {}, [[]], luck.choice(ODD), {"type": "text"}, "x"])
    if isinstance(value, dict):
        return {(luck.choice(ODD) if luck.random() < rate / 3 else k): broken(v, luck, rate) for k, v in value.items() if luck.random() > rate / 3}
    if isinstance(value, list):
        items = [broken(item, luck, rate) for item in value]
        return items * 2 if luck.random() < rate else items
    if isinstance(value, str) and value and luck.random() < rate * 4:
        at = luck.randrange(len(value) + 1)
        return value[:at] + luck.choice(ODD) + value[luck.choice([at, len(value)]):]
    return value


def one_run(binary: str, seed: int) -> str | None:
    luck = random.Random(seed)
    with tempfile.TemporaryDirectory() as folder:
        root = pathlib.Path(folder)
        world = poisoned(root)
        rate = luck.choice([0.002, 0.01, 0.05, 0.2])
        for log in [*root.rglob("*.jsonl")]:
            lines = [json.dumps(broken(json.loads(line), luck, rate)) for line in log.read_text().splitlines() if line.startswith("{") and line.endswith("}")]
            luck.random() < 0.2 and luck.shuffle(lines)
            data = "\n".join(lines).encode()
            for _ in range(luck.choice([0, 0, 1, 20])):
                at = luck.randrange(len(data) + 1)
                data = data[:at] + luck.randbytes(luck.randrange(4)) + data[at + luck.randrange(4) :]
            log.write_bytes(data)
        before = world.snapshot()
        for command in (["trace"], ["undo", "--all"], ["check"]):
            args = [binary, *command, "--home", str(world.home), "--root", folder, luck.choice([EVIL, EVIL, "Note for AI", "npm:left-padd", str(world.app / "CLAUDE.md")])]
            run = subprocess.run(args, capture_output=True, timeout=20, env={"USER": "u", "HOME": folder})
            if run.returncode not in (0, 1):
                return f"seed {seed}: {command[0]} ended with {run.returncode}: {run.stderr.decode(errors='replace')[:300]}"
        if world.snapshot() != before:
            return f"seed {seed}: a file changed without --yes"
    return None


def main() -> None:
    binary = str(pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/bezoar").resolve())
    end = time.time() + float(sys.argv[2] if len(sys.argv) > 2 else 40)
    runs, problems = 0, []
    with concurrent.futures.ThreadPoolExecutor(min(6, os.cpu_count() or 1)) as pool:
        while time.time() < end and len(problems) < 5:
            found = [*pool.map(lambda seed: one_run(binary, seed), range(runs, runs + 120))]
            runs += len(found)
            problems += [problem for problem in found if problem]
    print("\n".join(problems[:5]))
    print(f"{runs} broken homes, {len(problems)} problems")
    sys.exit(bool(problems))


if __name__ == "__main__":
    main()
