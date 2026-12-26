#!/bin/sh
# Records the calls that the JavaScript tests make to a module of src/: ./record.sh log/log-format log-format golden ...
# The first word is the module with its folder of src/, the others are test files. Run as root: the tests themselves run as the user nobody, on a
# copy of the tree, in which src/MODULE.js is MODULE.wrap.mjs and hands each call to the real one, src/MODULE-real.js.
# The copy stays: its folder is printed at the end.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../../.." && pwd)
node=${NODE_BIN:-/opt/node24/bin/node}
module=${1##*/}
folder=$(dirname "$1")
shift
work=$(mktemp -d /var/tmp/ksp-wire-record.XXXXXX)
mkdir "$work/tree" "$work/raw"
(cd "$repo" && git ls-files -z | grep -zv '^rust/' | xargs -0 cp --parents -t "$work/tree")
mv "$work/tree/src/$folder/$module.js" "$work/tree/src/$folder/$module-real.js"
cp "$here/$module.wrap.mjs" "$work/tree/src/$folder/$module.js"
cp "$here/note.mjs" "$work/tree/src/$folder/note.js"
chmod 755 "$work"
chown -R nobody "$work"
cd "$work/tree"
pids=
for f; do
  env -i PATH="$(dirname "$node"):/usr/bin:/bin" HOME="$work" TZ=UTC LANG=C.UTF-8 KSP_RAW="$work/raw" \
    setpriv --reuid=nobody --regid=nogroup --clear-groups \
    "$node" --import ./test/guard.js --test --test-reporter=dot "test/$f.test.js" > "$work/$f.log" 2>&1 &
  pids="$pids $!:$f"
done
for one in $pids; do
  wait "${one%%:*}" || { echo "${one#*:} failed:"; grep -m 8 -A2 '✖\|Error' "$work/${one#*:}.log" || true; }
done
"$node" "$here/pack.mjs" "$work" "$here/$module.jsonl.gz"
echo "the copy of the tree: $work"
