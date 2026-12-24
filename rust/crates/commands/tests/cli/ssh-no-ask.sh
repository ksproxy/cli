#!/bin/sh
# The stand-in ssh, but its `ssh -V`, which doctor runs right before the helper of the saved passwords, takes the place
# of the socket of that helper, in the temporary folder of the project, with a folder.
if [ "$1" = -V ]; then
    for sockets in "$KSPROXY_STATE_DIR"/d-*/s; do mkdir "$sockets/ask-sock"; done
fi
exec "$(dirname "$0")/ssh-master.sh" "$@"
