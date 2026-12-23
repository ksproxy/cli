#!/bin/sh
# Stands for `ssh -S SOCKET -O check`: the connection lives while the socket file is there. A committed file, so that no
# test runs a program that it has just written.
prev=
for word; do
    if [ "$prev" = -S ]; then socket=$word; fi
    prev=$word
done
[ -e "$socket" ] || exit 255
