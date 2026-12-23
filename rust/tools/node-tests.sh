#!/usr/bin/env bash
# Runs the test files of the Node version that start ksproxy, against a built Rust program.
#
#   rust/tools/node-tests.sh PROGRAM [REF]
#
# PROGRAM is the built ksproxy; REF is the Node tree the tests are taken from (default origin/main). In a copy of that
# tree, bin/ksproxy.js, src/web/main.js and src/ssh-askpass.js (when it is run, not when it is imported) become PROGRAM.
# Needs Node 24 (NODE=/path/to/node) and, when run as root, setpriv: the tests then run as the user nobody.
set -euo pipefail

[ $# -ge 1 ] || { echo "usage: $0 PROGRAM [REF]" >&2; exit 2; }
program=$(readlink -f "$1")
ref=${2:-origin/main}
node=$(readlink -f "${NODE:-$(command -v node)}")
repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)

files='agent-md-extra cli doctor-leftovers e2e-processes expose-run guard kube-group mcp-all mcp-stop mcp
  projects-sessions reconnect-cli secrets-cli self ssh-askpass ssh-askpass-server start-many start started
  web-page-process web-page-run web-page-store web-state-parts web-state'

# Failures that are not a fault of the program, as "file: name of the test": two look for the script of Node, and Node
# gives a child sockets as its standard streams, while the page reads the pipes that start gives it.
known=$(cat <<'KNOWN'
self: bin/ksproxy.js hands the process to runEntry
start: start --all opens
web-page-process: main.js runs the page
KNOWN
)

dir=$(mktemp -d /tmp/ksp-js-XXXXXX)
trap 'rm -rf "$dir"' EXIT
git -C "$repo" archive "$ref" | tar -x -C "$dir"
cp "$program" "$dir/ksproxy-rust"

# What makes a script of the tree become the program. The path is absolute: a test copies a script elsewhere.
become() {
  cat <<EOF2
import { fileURLToPath as programPath } from 'node:url';
const become = (env) => {
  process.removeAllListeners('warning');
  process.execve('$dir/ksproxy-rust', ['ksproxy', ...process.argv.slice(2)], env);
};
EOF2
}
{ echo '#!/usr/bin/env -S node --disable-sigusr1'; become; echo 'become(process.env);'; } > "$dir/bin/ksproxy.js"
{ become; echo "become({ ...process.env, KSPROXY_PART: 'page' });"; } > "$dir/src/web/main.js"
{
  become
  echo "if (process.argv[1] === programPath(import.meta.url)) become({ ...process.env, KSPROXY_PART: 'askpass' });"
  git -C "$repo" show "$ref:src/ssh-askpass.js" | sed '1{/^#!/d}'
} > "$dir/src/ssh-askpass.js"
mkdir "$dir/.results"

as_user=()
if [ "$(id -u)" = 0 ]; then
  chown -R 65534:65534 "$dir"
  as_user=(setpriv --reuid=65534 --regid=65534 --clear-groups)
fi

# A clean environment: a variable of the machine, such as NODE_EXTRA_CA_CERTS, changes what the program says.
printf '%s\n' $files | (cd "$dir" && "${as_user[@]}" env -i HOME="$dir" NODE_BIN="$node" PATH="$(dirname "$node"):/usr/bin:/bin" \
  xargs -P "${JOBS:-4}" -I{} sh -c '"$NODE_BIN" --import ./test/guard.js --test --test-timeout=60000 \
    --test-reporter=tap test/{}.test.js > .results/{} 2>&1 || true')

failed=0
for f in $files; do
  out=$dir/.results/$f
  pass=$(sed -n 's/^# pass //p' "$out" | tail -1)
  fail=$(sed -n 's/^# fail //p' "$out" | tail -1)
  printf '%-20s pass %-4s fail %s\n' "$f" "${pass:-?}" "${fail:-?}"
  if [ -z "$pass" ]; then
    failed=1
    tail -20 "$out"
    continue
  fi
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    expected=
    while IFS= read -r line; do
      case "$f: $name" in "$line"*) expected=1 ;; esac
    done <<<"$known"
    if [ -n "$expected" ]; then
      echo "  expected: $name"
    else
      echo "  FAILED: $name"
      failed=1
    fi
  done < <(sed -n 's/^ *not ok [0-9]* - //p' "$out")
done
exit "$failed"
