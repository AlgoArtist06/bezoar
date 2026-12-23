#!/bin/bash
# Builds Rattle's compiler, in ../rattle/rattle. It runs the steps of Rattle's own bootstrap.sh with two differences:
# it keeps finished stages, so that it goes on after an interruption, and it starts fewer processes at once.
# Run Rattle's bootstrap.sh instead if you have 32 GiB of memory.
set -euo pipefail
cd "$(dirname "$0")/../../rattle/rattle"
(cd ../antt && rustup target add x86_64-unknown-linux-musl)
# A job starts with this many GiB. One that needs more runs again with twice as much, beside fewer others.
export JOBS=${JOBS:-5} JOB_MEMORY=${JOB_MEMORY:-2}
source bootstrap/steps.sh
mkdir -p build/stage{1..5} build/done

# The original starts a process for every crate at once.
limit=${COMPILE_JOBS:-6}
nproc() { echo "$limit"; }
compile() {
  local crate job waiting jobs=()
  for crate in $(crates "$3"); do
    echo "  $(name "$crate")"
    [ ${#jobs[@]} -lt "$limit" ] || { wait "${jobs[0]}"; jobs=("${jobs[@]:1}"); }
    source_step "$1" "$2" "$crate" "${4:-object}" &
    jobs+=($!)
    source_step "$1" "$2" "$crate" interface &
    waiting=$!
    source_step "$1" "$2" "$crate" codegen-interface
    wait $waiting
  done
  for job in "${jobs[@]}"; do wait "$job"; done
}
export ANTT_CACHE_DIR=$PWD/build/stage1/antt-cache

once() {
  local mark=build/done/$1
  shift
  [ -e "$mark" ] && return
  echo "$(date -Is) start ${mark##*/}"
  set +e; (set -e; "$@"); local status=$?; set -e
  [ $status = 0 ] || { echo "$(date -Is) FAILED ${mark##*/}"; exit 1; }
  sync; touch "$mark"
  echo "$(date -Is) done ${mark##*/}"
}

stage0() { build_antt; generate_sources; bootstrap/mounts/generate.sh; }
stage2() { compile_with_prover build/stage1/bootstrap build/stage2; build_image; link build/stage1/bootstrap build/stage2 rattle --image $image; }
stage3() { optimize build/stage2/rattle build/stage3; link build/stage2/rattle build/stage3 rattle --image $image; }
o3() {
  optimize build/stage$(($1 - 1))/rattle build/stage$1 -O3 --profile compiler/cli/rattle/profile.txt
  link build/stage$(($1 - 1))/rattle build/stage$1 rattle --image $image
}
compare() { diff --recursive --brief build/stage4 build/stage5; install build/stage5/rattle build/rattle; sha256sum build/rattle; }

once stage0 stage0
once stage1 compile_with_antt build/stage1/bootstrap
once stage2 stage2
once stage3 stage3
once stage4 o3 4
once stage5 o3 5
once compare compare
