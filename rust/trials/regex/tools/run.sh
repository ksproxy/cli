#!/bin/sh
# run.sh JOBS-DIR GROUP...: both sides on the four parts of each group, then the counts with the shortest examples.
# NODE names Node 24, RUST the program, SIDE the ending of its results; the answers of Node are kept for the next run.
dir=$1; shift
here=$(cd "$(dirname "$0")/.." && pwd)
node=${NODE:-/opt/node24/bin/node}
rust=${RUST:-$here/target/release/ksproxy-regex-trial}
side=${SIDE:-rust}
for group in "$@"; do
  for part in 0 1 2 3; do
    job=$dir/$group.$part
    [ -f "$job.node" ] && [ "$job.node" -nt "$job" ] || "$node" "$here/tools/node-side.mjs" "$job" "$job.node" &
  done; wait
  for part in 0 1 2 3; do "$rust" compare "$dir/$group.$part" "$dir/$group.$part.$side" 2>/dev/null & done; wait
  for part in 0 1 2 3; do
    job=$dir/$group.$part
    "$node" "$here/tools/report.mjs" "$job" "$job.node" "$job.$side" "${EXAMPLES:-3}" > "$job.$side.report" &
  done; wait
  echo "== $group"; "$node" "$here/tools/sum.mjs" "$dir/$group".?."$side.report"
done
