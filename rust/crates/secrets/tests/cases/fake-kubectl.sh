#!/bin/sh
# A stand-in for `kubectl config view -o json`, as the one of test/secret-file.test.js: it prints the file that
# --kubeconfig names, so a test gives the JSON as the value. FAKE_VIEW: `fail` quotes the file and its path, `sleep` does
# not end, `big` prints more than the limit, `list` prints a list, `long` the file and then more
# spaces than the limit. FAKE_VIEW_LOG gets its arguments, KUBERC, KUBECTL_KUBERC
# and the modes. FAKE_VIEW_GO: it waits until that file is there, and makes FAKE_VIEW_GO.asked before.
for file; do :; done
if [ -n "$FAKE_VIEW_LOG" ]; then
    { echo "$*"; echo "$KUBERC $KUBECTL_KUBERC"; ls -ld "$file" | cut -c1-10; ls -ld "${file%/*}" | cut -c1-10; } > "$FAKE_VIEW_LOG"
fi
if [ -n "$FAKE_VIEW_GO" ]; then
    text=$(cat "$file")
    : > "$FAKE_VIEW_GO.asked"
    while [ ! -e "$FAKE_VIEW_GO" ]; do sleep 0.02; done
    echo "$text"
    exit 0
fi
case $FAKE_VIEW in
    fail) echo "error loading config file \"$file\": $(cat "$file")" >&2; exit 1 ;;
    sleep) exec sleep 60 ;;
    big) exec head -c 3000000 /dev/zero ;;
    long) cat "$file"; head -c 3000000 /dev/zero | tr '\0' ' ' ;;
    list) echo '[1]' ;;
    *) cat "$file" ;;
esac
