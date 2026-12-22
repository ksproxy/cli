#!/bin/sh
# Runs a command with /tmp as a Mac has it, a link to /private/tmp, so that what only a Mac showed shows on Linux.
# Needs root: the folders are changed in a mount namespace of its own, and nothing outside it sees them.
#   cd rust && ./mac-tmp.sh cargo test --workspace --no-fail-fast
# Not shown this way: a file system that takes upper and lower case for the same file.
set -e
if [ "$1" != "--inside" ]; then
    exec unshare -m sh "$(realpath "$0")" --inside "$(pwd -P)" "$@"
fi
here=$2
shift 2
root=$(mktemp -d)
mount -t tmpfs none "$root"
for entry in /*; do
    name=${entry#/}
    if [ "$name" = tmp ]; then
        continue
    elif [ -L "$entry" ]; then
        cp -P "$entry" "$root/$name"
    elif [ -d "$entry" ]; then
        mkdir "$root/$name"
        mount --rbind "$entry" "$root/$name"
    fi
done
mkdir -p "$root/private/tmp"
chmod 1777 "$root/private/tmp"
ln -s private/tmp "$root/tmp"
# The folder of the command may be under /tmp itself.
case $here in
    /tmp/*)
        mkdir -p "$root$here"
        mount --rbind "$here" "$root/private$here"
        ;;
esac
exec chroot "$root" env -u TMPDIR sh -c 'cd "$1" && shift && exec "$@"' sh "$here" "$@"
