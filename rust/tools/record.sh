#!/usr/bin/env bash
# Records the answers of the Node version and writes them to rust/answers.
# Usage: rust/tools/record.sh [-o OUT-DIR] [TEST-FILE...]   (without test files: the whole suite, about 6 minutes)
# Run it as root or as any other user. As root it runs the tests as the user tester, which it creates when missing.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
out=$repo/rust/answers
if [[ ${1:-} == -o ]]; then
  mkdir -p "$2"
  out=$(cd "$2" && pwd)
  shift 2
fi
if (($# == 0)); then set -- 'test/*.test.js'; fi

node_bin=${NODE_BIN:-/opt/node24/bin}
[[ -x $node_bin/node ]] || node_bin=$(dirname "$(command -v node)")

# A fixed folder, made new for each run: the recorded lines hold its name, and it is no home folder.
work=/var/tmp/ksproxy-record
rm -rf "$work"
mkdir -m 755 "$work"
mkdir "$work/tree" "$work/home" "$work/out" "$work/lines" "$work/answers"
tar -C "$repo" --exclude=./.git --exclude=./rust/answers --exclude=./node_modules -cf - . | tar -C "$work/tree" -xf -

run=(env -i "PATH=$node_bin:/usr/local/bin:/usr/bin:/bin" "HOME=$work/home" LANG=C.UTF-8 TZ=UTC USER=user LOGNAME=user)
if ((EUID == 0)); then
  id -u tester >/dev/null 2>&1 || useradd -m tester
  chown -R tester: "$work"
  run=(setpriv --reuid=tester --regid="$(id -g tester)" --init-groups "${run[@]}")
fi

cd "$work/tree"
status=0
# The test files are given to node as patterns, as npm test does.
"${run[@]}" "REC_TREE=$work/tree" "REC_OUT=$work/out" timeout 900 \
  node --import ./test/guard.js --import ./rust/tools/record.mjs --test "$@" >"$work/test.log" 2>&1 || status=$?
grep -E '^ℹ (tests|pass|fail|skipped)' "$work/test.log" || true
# 1 is a failed test; anything else means the run did not finish.
if ((status > 1)); then
  echo "the test run ended with status $status, see $work/test.log" >&2
  exit 1
fi

# A wrong pattern runs no test and leaves no line: keep the old answers then.
if ! compgen -G "$work/out/*.jsonl" >/dev/null; then
  echo "nothing was recorded, see $work/test.log" >&2
  exit 1
fi

"${run[@]}" node rust/tools/rename.mjs "$work/out" "$work/lines/all.jsonl"
"${run[@]}" node --import ./rust/tools/record.mjs rust/tools/replay.mjs "$work/tree" "$work/lines" "$work/answers"

mkdir -p "$out"
rm -f "$out"/*.jsonl.gz "$out/REPORT.json"
cp "$work"/answers/* "$out/"
echo "written to $out; the log of the tests is $work/test.log"
