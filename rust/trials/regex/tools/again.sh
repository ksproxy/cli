#!/bin/sh
# again.sh JOBS-DIR GROUP...: asks every pattern that differs again, each in a Node process of its own.
dir=$1; shift
here=$(cd "$(dirname "$0")/.." && pwd)
node=${NODE:-/opt/node24/bin/node}
rust=${RUST:-$here/target/release/ksproxy-regex-trial}
side=${SIDE:-rust}
for group in "$@"; do
  for part in 0 1 2 3; do (
    job=$dir/$group.$part
    "$node" "$here/tools/report.mjs" "$job" "$job.node" "$job.$side" 0 "$job.again" > /dev/null
    EACH=1 "$node" "$here/tools/node-side.mjs" "$job.again" "$job.again.node"
    "$rust" compare "$job.again" "$job.again.$side" 2>/dev/null
    "$node" "$here/tools/report.mjs" "$job.again" "$job.again.node" "$job.again.$side" "${EXAMPLES:-3}" > "$job.again.$side.report"
  ) & done; wait
  echo "== $group, again"; "$node" "$here/tools/sum.mjs" "$dir/$group".?.again."$side.report"
done
