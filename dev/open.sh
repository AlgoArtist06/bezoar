#!/bin/bash
# The open goals of one crate, short: dev/open.sh CRATE [--only PREFIX]. The whole text is in target/CRATE.log.
cd "$(dirname "$0")/.." && timeout 115 dev/prove.sh "$@" > "target/$1.log"
grep -E "^error|goal [a-zA-Z_-]+.*line|passes its trial" "target/$1.log" | cut -c1-330
awk '/^error/ { show = !/has goals/; n = 0 } show && n++ < 16' "target/$1.log" | grep -v "^error" | cut -c1-420 | head -${LINES_SHOWN:-45}
