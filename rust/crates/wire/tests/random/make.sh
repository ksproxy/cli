#!/bin/sh
# Makes the random calls and the answers of Node again: ./make.sh token log-format ...   Run as root: Node itself runs
# as the user nobody, on a copy of the tree, which stays: its folder is printed at the end.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-wire-random.XXXXXX)
mkdir "$work/tree" "$work/tmp" "$work/out" "$work/random"
(cd "$repo" && git ls-files -z src package.json | xargs -0 cp --parents -t "$work/tree")
cp "$here"/*.mjs "$work/random/"
chmod 755 "$work"
chown -R nobody "$work"
pids=
for name; do
  env -i PATH=/usr/bin:/bin HOME="$work/tmp" TMPDIR="$work/tmp" TZ="${KSP_TZ:-UTC}" KSP_TREE="$work/tree" KSP_OUT="$work/out" \
    setpriv --reuid=nobody --regid=nogroup --clear-groups "$node" "$work/random/$name.mjs" &
  pids="$pids $!"
done
for pid in $pids; do wait "$pid"; done
cp "$work"/out/*.jsonl.gz "$here/"
echo "the copy of the tree: $work"
