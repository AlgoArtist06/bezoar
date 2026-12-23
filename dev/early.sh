#!/bin/bash
# Bazel with the stage 2 compiler, for proofs while the final one is being built: dev/early.sh build //plan:plan.dev
export PATH="$PATH:$HOME/agent-recall/toolchain/bin"
cd "$(dirname "$0")/.." && command=$1 && shift
exec nice bazel "$command" --@rattle//bazel:rattle=//early:rattle_early --color=no --curses=no \
  --show_progress_rate_limit=20 --local_resources=memory=7500 --jobs=4 "$@"
