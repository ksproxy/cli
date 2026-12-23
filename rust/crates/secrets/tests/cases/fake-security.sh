#!/bin/sh
# A stand-in for the macOS program security, as test/fixtures/fake-security.js. FAKE_KEYCHAIN is a folder: items/ holds
# one file for each item, "SERVICE ACCOUNT", and log one line for each call: program|argument|...|=standard input.
# FAKE_KEYCHAIN_MODE: `unreachable` exits 36 as without a desktop session, `no-load` only the load does, `other` gives
# another text than the one saved, `hang` does not end. FAKE_KEYCHAIN_AFTER: a file that appears after the call of
# that name (-i or find-generic-password), for a stop in between.
line=security
for word; do line="$line|$word"; done
input=
if [ "$1" = -i ]; then input=$(cat); fi
printf '%s|=%s\n' "$line" "$input" >> "$FAKE_KEYCHAIN/log"
case "$FAKE_KEYCHAIN_MODE $1" in
    unreachable* | 'no-load find-generic-password') exit 36 ;;
    hang*) exec sleep 60 ;;
esac
case $1 in
    find-generic-password)
        if [ "$FAKE_KEYCHAIN_MODE" = other ]; then echo other; exit 0; fi
        [ -f "$FAKE_KEYCHAIN/items/$3 $5" ] || exit 44
        cat "$FAKE_KEYCHAIN/items/$3 $5"
        echo ;;
    -i)
        set -- $input
        mkdir -p "$FAKE_KEYCHAIN/items"
        printf '%s' "$8" > "$FAKE_KEYCHAIN/part.$$"
        mv "$FAKE_KEYCHAIN/part.$$" "$FAKE_KEYCHAIN/items/$4 $6"
        set -- -i ;;
    *) exit 2 ;;
esac
if [ "$FAKE_KEYCHAIN_AFTER" = "$1" ]; then : > "$FAKE_KEYCHAIN/stopped"; fi
exit 0
