#!/bin/sh
# Records the calls of the JavaScript tests of the kind ssh into calls-N.jsonl.gz. Run as root: the tests themselves run
# as the user nobody, on a copy of the tree, several files at a time.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-ssh-record.XXXXXX)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree"
(cd "$repo" && git ls-files -z | grep -zv '^rust/' | xargs -0 cp --parents -t "$work/tree")
cp "$here/record.mjs" "$work/record.mjs"
# The tests make their folders in /tmp: in the copy, inside the folder of the file.
sed -i "s|root = '/tmp'|root = process.env.TMPDIR|" "$work/tree/test/temp.js"
sed -i "s|'/tmp/ksp-guard-'|process.env.TMPDIR + '/ksp-guard-'|" "$work/tree/test/guard.js"
chmod 755 "$work"
one() {
  mkdir -p "$work/$1/tmp"
  : > "$work/$1/raw.jsonl"
  chown -R nobody "$work/$1"
  env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work/$1/tmp" TMPDIR="$work/$1/tmp" KSP_TREE="$work/tree" \
    KSP_OUT="$work/$1/raw.jsonl" setpriv --reuid=nobody --regid=nogroup --clear-groups \
    "$node" --import "$work/record.mjs" --test --test-reporter=dot "test/$1.test.js" > "$work/$1/log" 2>&1 \
    || { echo "$1 failed:"; grep -m 20 -A3 'Error\|✖' "$work/$1/log" || tail -20 "$work/$1/log"; }
}
chown -R nobody "$work/tree"
cd "$work/tree"
running=0
for f in ssh-block ssh-named ssh-init ssh ssh-extra jumps-ssh jumps-tools jumps-inventory rules-syntax identity-file \
  ssh-password tools tools-extra review-tools golden credentials kinds-contract; do
  [ -f "test/$f.test.js" ] || { echo "no test/$f.test.js"; continue; }
  one "$f" &
  running=$((running + 1))
  [ $((running % 4)) -ne 0 ] || wait
done
wait
wc -l "$work"/*/raw.jsonl
rm -f "$here"/calls-*.jsonl.gz
"$node" "$here/pack.mjs" "$here/calls" 6000 "$work"/*/raw.jsonl
