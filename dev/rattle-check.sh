#!/bin/bash
# Type-checks every crate with Rattle's own front end, with no proofs, and lowers every body.
# dev/rattle-check.sh COMPILER LIBRARY-FOLDER
set -uo pipefail
compiler=$1 library=$2 out=target/rattle
cd "$(dirname "$0")/.." && mkdir -p $out
check() {
  local name=$1 root=$2 options=() step
  shift 2
  for it in core std; do options+=(--interface "$library/$it.interface" --codegen-interface "$library/$it.codegen-interface"); done
  for it; do options+=(--interface $out/$it.interface --codegen-interface $out/$it.codegen-interface); done
  for step in interface codegen-interface object; do
    [ $step = object ] && options+=(--baseline)
    nice "$compiler" $step --crate-name $name --output $out/$name.$step "${options[@]}" $root 2>&1 | grep -v 'no theorem covers' || true
    [ -s $out/$name.$step ] || { echo "== $name: refused by $step"; return 1; }
  done
  echo "== $name: accepted"
}
rm -f $out/*interface
check bytes bytes/src/lib.rt && { check trace trace/src/lib.rt bytes & check undo undo/src/lib.rt bytes & wait; check plan plan/src/lib.rt bytes trace; }
check json json/src/lib.rt
check bezoar bezoar/src/main.rs bytes json plan trace undo
