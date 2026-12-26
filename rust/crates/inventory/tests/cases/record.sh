#!/bin/sh
# Records what the JavaScript tests give to the inventory, then what Node answers, into cases.jsonl.gz. Run as root:
# the tests themselves run as the user nobody, on a copy of the tree.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-inv-record.XXXXXX)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree" "$work/tmp"
(cd "$repo" && git ls-files -z | grep -zv '^rust/' | xargs -0 cp --parents -t "$work/tree")
cp "$here/record.mjs" "$work/record.mjs"
# The tests make their folders in /tmp: in the copy, inside the folder that is written down.
sed -i "s|root = '/tmp'|root = process.env.TMPDIR|" "$work/tree/test/temp.js"
sed -i "s|'/tmp/ksp-guard-'|process.env.TMPDIR + '/ksp-guard-'|" "$work/tree/test/guard.js"
sed -i "s|'/tmp', 'ks-sp-'|process.env.TMPDIR, 'ks-sp-'|" "$work/tree/test/start-helpers.js"
: > "$work/raw.jsonl"
chmod 755 "$work"
chown -R nobody "$work"
cd "$work/tree"
files=$(grep -lE "src/(inventory/inventory|ports/portforward)\.js" test/*.test.js)
# A failed test does not stop the recording: only what the tests give is taken.
env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work/tmp" TMPDIR="$work/tmp" KSP_TREE="$work/tree" \
  KSP_OUT="$work/raw.jsonl" setpriv --reuid=nobody --regid=nogroup --clear-groups \
  timeout 500 "$node" --import ./test/guard.js --import "$work/record.mjs" --test --test-timeout=60000 \
  --test-reporter=dot $files > "$work/log" 2>&1 || true
wc -l "$work/raw.jsonl"
"$node" "$here/make.mjs" from "$work/raw.jsonl" "$here/cases.jsonl.gz"
