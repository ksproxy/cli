#!/bin/sh
# Records the calls of the JavaScript tests to the modules of this part, and packs them into *.jsonl.gz here. Run as
# root: the tests themselves run as the user nobody, on a copy of the tree. In the copy each module is renamed to
# *.real.js, and a module of its name records each call and hands it on (record.mjs).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
work=$(mktemp -d /var/tmp/ksp-sql-record.XXXXXX)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree" "$work/tmp" "$work/out"
(cd "$repo" && git ls-files -z | grep -zv '^rust/' | xargs -0 cp --parents -t "$work/tree")
cp "$here/record.mjs" "$work/record.mjs"
(cd "$work/tree" && "$node" "$work/record.mjs" wrap)
chmod 755 "$work"
chown -R nobody "$work"
cd "$work/tree"
for f in $(cd test && grep -lE "kinds/(engines/sql|mysql|postgres|sqlite)" *.test.js | sed 's/\.test\.js$//') sql-session trust-sql kinds-contract; do
  env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work/tmp" TMPDIR="$work/tmp" KSP_OUT="$work/out/$f.jsonl" KSP_WORK="$work" \
    setpriv --reuid=nobody --regid=nogroup --clear-groups \
    "$node" --import "$work/record.mjs" --test --test-reporter=dot "test/$f.test.js" > "$work/$f.log" 2>&1 \
    || { echo "$f failed:"; grep -m 20 -A3 'Error\|✖' "$work/$f.log" || tail -20 "$work/$f.log"; }
  rm -rf "$work/tmp" && mkdir "$work/tmp" && chown nobody "$work/tmp"
done
"$node" "$work/record.mjs" pack "$work/out" "$here"
