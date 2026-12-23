#!/bin/bash
# Bazel with settings that fit this machine: dev/bazel.sh build //...
export PATH="$PATH:$HOME/agent-recall/toolchain/bin"
cd "$(dirname "$0")/.." && exec nice bazel "$1" --color=no --curses=no --show_progress_rate_limit=20 "${@:2}"
