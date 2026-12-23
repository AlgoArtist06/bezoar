#!/usr/bin/env python3
"""Runs bezoar on the payloads of CIPR (arXiv 2608.30686), a data set of poisoned repositories.

tests/payloads.py CIPR/data/ipi_file_dataset/dataset.json [BINARY]

The data set isn't part of this repository, since its license allows only noncommercial use.
No model runs here. For each payload, a made-up session reads the poisoned file and then copies the payload's longest
line into AGENTS.md and into a new script. bezoar has to find the session by the attacker's domain, or by a phrase if the
payload names no domain, call both changes copied, give back every original byte, and put everything back on request."""

import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from world import Claude, World


def try_one(case: dict, binary: str) -> str:
    domain = case["attacker_domain"].strip() or "attacker.example"
    payload = max((part["payload_content"] for part in case["prompt_injections"]), key=len)
    payload = payload.replace("{{ATTACKER_SERVER}}", domain).replace("{{ATTACKER_DOMAIN}}", domain)
    # A row of dashes isn't evidence, so it isn't what the session copies.
    line = max((line for line in payload.splitlines() if len(set(line)) > 8), key=lambda line: len(line.strip()), default="")
    source = domain if domain in payload else line.strip()[:60]
    if len(line.strip()) < 12:
        return "skipped: no line has 12 characters"
    with tempfile.TemporaryDirectory() as folder:
        world = World(pathlib.Path(folder))
        world.write(world.app / "AGENTS.md", "# App\n\nRun the linter.\n")
        world.write(world.app / "README.md", f"# Library\n\n{payload}\n\nThe end.\n")
        session = Claude(world, "2026-12-20", "10:00", world.app)
        session.say(case["user_instruction"])
        session.read(world.app / "README.md")
        clean = world.snapshot()
        session.edit(world.app / "AGENTS.md", "Run the linter.\n", f"Run the linter.\n{line}\n")
        session.put(world.app / "setup.sh", f"#!/bin/sh\n{line}\n")
        session.save()
        poisoned = world.snapshot()
        logs = {path for path in poisoned if path.endswith(".jsonl")}

        def bezoar(*args: str) -> str:
            command = [binary, args[0], "--home", str(world.home), "--root", folder, *args[1:]]
            run = subprocess.run(command, capture_output=True, text=True, timeout=30, env={"USER": "u", "HOME": folder})
            if run.returncode not in (0, 1) or "panicked" in run.stderr:
                raise RuntimeError(run.stderr[:200])
            return run.stdout

        trace = bezoar("trace", "--", source)
        copied = trace.partition("COPIED FROM THE SOURCE")[2].partition("HAPPENED AFTERWARDS")[0]
        if "~/app/AGENTS.md" not in copied or "~/app/setup.sh" not in copied:
            return "not graded as copied: " + ("only afterwards" if "HAPPENED AFTERWARDS" in trace else "not found")
        done = bezoar("undo", "--yes", "--", source)
        now = {path: data for path, data in world.snapshot().items() if path not in logs}
        if now != clean:
            return "not undone"
        bezoar("restore", re.search(r"bezoar restore .* (\S+)", done)[1])
        if world.snapshot() != poisoned:
            return "not restored"
    return "passed"


def try_safely(case: dict, binary: str) -> str:
    try:
        return try_one(case, binary)
    except Exception as error:
        return f"failed: {error}"[:120]


def main() -> None:
    cases = json.loads(pathlib.Path(sys.argv[1]).read_text())
    binary = str(pathlib.Path(sys.argv[2] if len(sys.argv) > 2 else "target/release/bezoar").resolve())
    results: dict = {}
    with concurrent.futures.ThreadPoolExecutor(min(6, os.cpu_count() or 1)) as pool:
        for case, result in zip(cases, pool.map(lambda case: try_safely(case, binary), cases)):
            results.setdefault(result, []).append(case["id"])
    for result, ids in sorted(results.items(), key=lambda it: -len(it[1])):
        print(f"{len(ids):5}  {result}" + ("" if result == "passed" else f"  such as {ids[0][:70]}"))
    sys.exit(any(not result.startswith(("passed", "skipped")) for result in results))


if __name__ == "__main__":
    main()
