#!/bin/bash
# The facts known at each open goal, shortened: dev/facts.sh CRATE [FUNCTION]
sed -E 's/, result = [a-z_0-9-]+\.result//; s/ ?alloc-Global-Value//g; s/vec-Vec-Value/Vec/g; s/slice-RefSlice-Value/Slice/g; s/option-Option-Value/Option/g; s/option-Option-make-//g; s/; range(-[a-z]+)? : [^;]*\(address_space target\)//g' "$(dirname "$0")/../target/$1.log" |
  grep -vE "^      (this-call|target|wide|ranges)|loop-[a-z]* is \{|measure is|range-length|from Rattle|pub |mod proofs|A tactic sees|answer each|goal is false" |
  awk -v f="$2" '/^error/ { show = f == "" || index($0, "`" f "`") } show' | cut -c1-${WIDTH:-300}
