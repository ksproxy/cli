#!/bin/sh
# Records the calls of the JavaScript tests to one kind of this part into KIND.jsonl.gz, as
# rust/crates/local/tests/cases/record.sh does. Run as root: the tests themselves run as the user nobody, on a copy of
# the tree.
#   tests/cases/record.sh redis
# A second argument names the test files to run, in place of every file that names the kind.
set -eu
kind=$1
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-data-record.XXXXXX)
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
files=${2:-$(cd test && grep -l "kinds/$kind/\|$kind" ./*.test.js | sed 's|^\./||; s|\.test\.js$||')}
for f in $files; do
  env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work/tmp" TMPDIR="$work/tmp" KSP_TREE="$work/tree" \
    KSP_KIND="$kind" KSP_OUT="$work/raw.jsonl" setpriv --reuid=nobody --regid=nogroup --clear-groups \
    timeout 600 "$node" --import "$work/record.mjs" --test --test-reporter=dot "test/$f.test.js" \
    > "$work/$f.log" 2>&1 || { echo "$f failed:"; grep -m 10 -A3 '✖' "$work/$f.log" || tail -5 "$work/$f.log"; }
  rm -rf "$work/tmp" && mkdir "$work/tmp" && chown nobody "$work/tmp"
done
"$node" "$here/pack.mjs" "$work/raw.jsonl" "$here/$kind.jsonl.gz"
