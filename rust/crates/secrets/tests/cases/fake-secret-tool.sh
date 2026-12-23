#!/bin/sh
# A stand-in for the Linux program secret-tool, as test/fixtures/fake-secret-tool.js. Its variables are those of
# fake-security.sh; `unreachable` writes a message and exits 1, as without a session bus.
line=secret-tool
for word; do line="$line|$word"; done
input=
if [ "$1" = store ]; then input=$(cat); fi
printf '%s|=%s\n' "$line" "$input" >> "$FAKE_KEYCHAIN/log"
case "$FAKE_KEYCHAIN_MODE $1" in
    unreachable* | 'no-load lookup') echo 'secret-tool: Cannot autolaunch D-Bus' >&2; exit 1 ;;
    hang*) exec sleep 60 ;;
esac
case $1 in
    lookup)
        [ -f "$FAKE_KEYCHAIN/items/$3 $5" ] || exit 1
        cat "$FAKE_KEYCHAIN/items/$3 $5" ;;
    store)
        mkdir -p "$FAKE_KEYCHAIN/items"
        printf '%s' "$input" > "$FAKE_KEYCHAIN/part.$$"
        mv "$FAKE_KEYCHAIN/part.$$" "$FAKE_KEYCHAIN/items/$4 $6" ;;
    *) exit 2 ;;
esac
if [ "$FAKE_KEYCHAIN_AFTER" = "$1" ]; then : > "$FAKE_KEYCHAIN/stopped"; fi
exit 0
