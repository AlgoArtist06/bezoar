#!/bin/bash
# Checks the specs, and the laws that hold of them, with AnTT alone. It takes seconds.
cd "$(dirname "$0")/antt"
export PATH="$PATH:$PWD/../../../rattle/rattle/build/cargo/release" ANTT_CACHE_DIR="$PWD/../../target/antt-cache"
mkdir -p "$ANTT_CACHE_DIR" && python3 mounts.py && exec nice antt check "$@" src
