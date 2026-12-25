#!/bin/sh
# compared.sh LOG VERSION: fails when the log of a test run says that a comparison beside Node compared nothing, or with
# another version of Node than VERSION, or says of no comparison at all. The lines are those of
# rust/crates/screen/tests/beside/node.rs.
set -eu
log=$1
want=v$2
if grep -ao 'beside Node: nothing is compared.*' "$log"; then
    echo "a test compared nothing" >&2
    exit 1
fi
said=$(grep -ao 'beside Node: compared with v[0-9.]* ([^)]*)' "$log" || true)
if [ -z "$said" ]; then
    echo "no test says what it compared with" >&2
    exit 1
fi
printf '%s\n' "$said" | sort | uniq -c
if printf '%s\n' "$said" | grep -vF "compared with $want "; then
    echo "a test compared with another Node than $want" >&2
    exit 1
fi
