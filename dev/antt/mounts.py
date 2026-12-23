#!/usr/bin/env python3
"""Writes the project files that let `antt check src` check the specs without Rattle's compiler."""
import json, pathlib

here = pathlib.Path(__file__).resolve().parent
base = {"std": "rattle/antt/lib", "native": "rattle/antt/lib/native"}
uses = {
    "trace-types": [],
    "undo-types": [],
    "plan-types": [],
    "bytes-specs": [],
    "json-types": [],
    "json-specs": ["json-types"],
    "trace-specs": ["trace-types"],
    "undo-specs": ["undo-types", "bytes-specs"],
    "plan-specs": ["plan-types", "trace-types", "bytes-specs"],
}
up = "../" * 3


def write(folder: pathlib.Path, name: str, mounts: list[str], deep: str) -> None:
    folder.mkdir(exist_ok=True)
    found = {key: f"{deep}{up}{path}" for key, path in base.items()}
    if deep:
        # A library's own files import each other by the name that Rattle gives it.
        crate, kind = folder.name.split("-")
        found[f"Rattle.{crate}.{kind}"] = "."
    for mount in mounts:
        crate, kind = mount.split("-")
        found[f"Rattle.{crate}.{kind}"] = f"{deep}{mount}"
    text = json.dumps({"name": name, "mounts": found, "native-extensions": ["nat"]}, indent=2)
    (folder / "antt-project.json").write_text(text + "\n")


write(here, "BezoarSpecs", list(uses), "")
for mount, needs in uses.items():
    write(here / mount, "Bezoar" + mount.title().replace("-", ""), needs, "../")
