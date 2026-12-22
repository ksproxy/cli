#!/bin/sh
# Records the calls of the JavaScript tests of the kind local into calls.jsonl. Run as root: the tests themselves run
# as the user nobody, on a copy of the tree.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-local-record.XXXXXX)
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
for f in local-named local-block local-paths local-programs protect-local started rules-local local-decide \
  doctor-hooks-core golden local-inventory review-local web-state-parts kinds-contract; do
  env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work/tmp" TMPDIR="$work/tmp" KSP_TREE="$work/tree" \
    KSP_OUT="$work/raw.jsonl" setpriv --reuid=nobody --regid=nogroup --clear-groups \
    "$node" --import "$work/record.mjs" --test --test-reporter=dot "test/$f.test.js" > "$work/$f.log" 2>&1 \
    || { echo "$f failed:"; grep -m 20 -A3 'Error\|✖' "$work/$f.log" || tail -20 "$work/$f.log"; }
  # What one file leaves behind is not part of the next.
  rm -rf "$work/tmp" && mkdir "$work/tmp" && chown nobody "$work/tmp"
done
"$node" "$here/pack.mjs" "$work/raw.jsonl" "$here/calls.jsonl"
