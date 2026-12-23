#!/bin/bash
# Checks one crate's proofs and prints only what is open: dev/prove.sh CRATE [--only PREFIX]
crate=$1; shift
"$(dirname "$0")/bazel.sh" run "//$crate:$crate.dev" -- "$@" 2>&1 | grep -vE "^(INFO|Loading|Analyzing|Computing|WARNING|Target|  bazel-bin|$)"
