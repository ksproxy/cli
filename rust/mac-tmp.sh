#!/bin/sh
# Runs a command in folders that are those of a Mac where it showed, so that what only a Mac showed shows on Linux:
# - /tmp is a link to /private/tmp, /var one to /private/var, and TMPDIR a long folder under /var/folders
# - /bin is a folder of its own with the programs that a Mac has there; all others are in /usr/bin only
# - the command runs as a user who is not root, of a group that others share (20, staff on a Mac), umask 022. With
#   cargo, the build stays root and each test program runs as that user. MAC_ROOT=1 keeps root.
# Needs root: the folders are changed in a mount namespace of its own, and nothing outside it sees them.
#   cd rust && ./mac-tmp.sh cargo test --workspace --no-fail-fast
# Not shown this way: a file system that takes upper and lower case for the same file, the lack of /proc and of GNU
# options, and the programs of a Mac that this machine does not have (as launchctl).
set -e
if [ "$1" != "--inside" ]; then
    # The whole checkout is seen, not only the folder of the command: the tests read what lies beside rust/.
    top=$(git rev-parse --show-toplevel 2>/dev/null || pwd -P)
    exec unshare -m sh "$(realpath "$0")" --inside "$(pwd -P)" "$(realpath "$top")" "$@"
fi
here=$2
top=$3
shift 3
umask 022
root=$(mktemp -d)
mount -t tmpfs none "$root"
chmod 755 "$root"
# The entries of the folder $1, but for those named after it, as they are in the folder $root$1.
mirror() {
    from=$1
    shift
    for entry in "${from%/}"/*; do
        case " $* " in *" ${entry##*/} "*) continue ;; esac
        if [ -L "$entry" ]; then
            cp -P "$entry" "$root$entry"
        elif [ -d "$entry" ]; then
            mkdir "$root$entry"
            mount --rbind "$entry" "$root$entry"
        fi
    done
}
mirror / tmp var bin private

mkdir -p "$root/private/tmp" "$root/private/var"
chmod 1777 "$root/private/tmp"
ln -s private/tmp "$root/tmp"
mount -t tmpfs none "$root/private/var"
chmod 755 "$root/private/var"
ln -s private/var "$root/var"
for entry in /var/*; do
    name=${entry##*/}
    if [ -L "$entry" ]; then
        cp -P "$entry" "$root/private/var/$name"
    elif [ -d "$entry" ]; then
        mkdir "$root/private/var/$name"
        mount --rbind "$entry" "$root/private/var/$name"
    fi
done
# As the Mac names it, through the link.
folder=/var/folders/kl/lhh6k5f533nfshpqxfwsbm7r0000gn/T/
mkdir -p "$root/private$folder"
chmod 700 "$root/private$folder"

mkdir "$root/bin"
for name in bash cat chmod cp csh dash date dd df echo ed expr hostname kill ksh launchctl link ln ls mkdir mv pax ps \
    pwd realpath rm rmdir sh sleep stty sync tcsh test unlink zsh; do
    if program=$(command -v "/bin/$name"); then
        : >"$root/bin/$name"
        mount --bind "$(realpath "$program")" "$root/bin/$name"
    fi
done

# The checkout may be under /tmp itself, which is a new folder here.
case $top in
    /tmp/*)
        mkdir -p "$root/private$top"
        mount --rbind "$top" "$root/private$top"
        ;;
esac

user=501
if [ -z "$MAC_ROOT" ]; then
    home=/Users/mac
    mkdir -p "$root$home"
    chown $user:20 "$root$home" "$root/private$folder"
    # A user with a home folder of its own, for who asks the system for it.
    { cat /etc/passwd && echo "mac:x:$user:20::$home:/bin/sh"; } >"$root/private/var/passwd"
    mount --bind "$root/private/var/passwd" "$root/etc/passwd"
    # What runs a program as that user.
    # Node is on the PATH of who works on a Mac, and the stand-in programs of the tests are written for it.
    path=/usr/bin:/bin:/usr/sbin:/sbin
    if node=$(command -v node); then
        path=$path:$(dirname "$node")
    fi
    cat >"$root/private/var/as-mac" <<AS
#!/bin/sh
umask 022
exec setpriv --reuid=$user --regid=20 --clear-groups env HOME=$home USER=mac LOGNAME=mac \\
    PATH=$path "\$@"
AS
    chmod 755 "$root/private/var/as-mac"
    if [ "$1" = cargo ]; then
        target=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
        # A process group of its own: a test may change what its whole group has, and cargo, of root, is not in it.
        export "CARGO_TARGET_${target}_RUNNER=setsid -w /var/as-mac"
    else
        set -- /var/as-mac "$@"
    fi
fi
exec chroot "$root" env TMPDIR=$folder sh -c 'cd "$1" && shift && exec "$@"' sh "$here" "$@"
