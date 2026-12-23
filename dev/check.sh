#!/bin/bash
# Checks the specs, and the laws that hold of them, with AnTT alone. It takes seconds.
export PATH="$PATH:$HOME/agent-recall/toolchain/bin" ANTT_CACHE_DIR="${ANTT_CACHE_DIR:-$HOME/agent-recall/toolchain/antt-cache}"
cd "$(dirname "$0")/antt" && python3 mounts.py && exec nice antt check "$@" src
