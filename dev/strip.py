#!/usr/bin/env python3
"""Writes the Rattle crates as plain Rust, without their contracts, so that cargo can build and test them.

This is only for development. The product is built by Bazel, from the .rt files themselves."""
import re, sys, pathlib

root = pathlib.Path(__file__).resolve().parent.parent
out = root / "target/plain"


def without_braces(text: str, word: str) -> str:
    """Removes `word name? { .. }`, with nested braces."""
    pattern = re.compile(r"(?m)^[ \t]*" + word + r"\b[^{\n]*\{")
    while found := pattern.search(text):
        depth, end = 1, found.end()
        while depth:
            depth += {"{": 1, "}": -1}.get(text[end], 0)
            end += 1
        while end < len(text) and text[end] in " ;,":
            end += 1
        end += text[end : end + 1] == "\n"
        text = text[: found.start()] + text[end:]
    return text


for source in sorted([*root.glob("*/src/**/*.rt"), *root.glob("json/src/*.rs")]):
    text = source.read_text()
    for word in ("requires", "ensures", r"impl Model", "ghost", r"prove!"):
        text = without_braces(text, word)
    text = text.replace("use core::marker::Model;\n", "")
    text = re.sub(r"(?m)^[ \t]*#!?\[(total|never_panics|partial|unconfined|targets\(.*\)|derive\(Drop\))\]\n", "", text)
    text = text.replace("derive(Clone, Drop)", "derive(Clone, Debug, PartialEq)")
    target = out / source.relative_to(root).with_suffix(".rs")
    target.parent.mkdir(parents=True, exist_ok=True)
    if not target.exists() or target.read_text() != text:
        target.write_text(text)
