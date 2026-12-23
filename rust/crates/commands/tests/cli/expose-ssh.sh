#!/bin/sh
# Stands for ssh, for the tests of expose: `-O check` as fake-ssh.sh, and a command prints its words. A committed file.
prev=
check=
for word; do
    if [ "$prev" = -S ]; then socket=$word; fi
    if [ "$prev" = -O ] && [ "$word" = check ]; then check=1; fi
    last=$word
    prev=$word
done
if [ -n "$check" ]; then
    [ -e "$socket" ] || exit 255
    exit 0
fi
if [ "$last" = slow ]; then
    printf '%s\n' "$$" >"${KSPROXY_EXPOSE_PID_FILE:?}"
    exec sleep 60
fi
printf 'ran %s\n' "$last"
