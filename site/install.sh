#!/bin/sh
# Installs ksproxy as one program file, without Node.js:
#
#   curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
#
# KSPROXY_VERSION      the release to install; the newest one when it is not set
# KSPROXY_INSTALL_DIR  the folder for ksproxy; ~/.local/bin when it is not set
#
# Everything is in main, which the last line calls: a download cut in the middle runs nothing.

main() {
  set -eu

  npm_line='The npm install works (it needs Node.js 22.14 or later, on Node.js 23: 23.7 or later): npm install -g @ksproxy/cli'
  tmp=
  new=

  die() {
    for line in "$@"; do
      printf 'ksproxy install: %s\n' "$line" >&2
    done
    exit 1
  }

  cleanup() {
    if [ -n "$new" ]; then rm -f "$new"; fi
    if [ -n "$tmp" ]; then rm -rf "$tmp"; fi
  }

  # Downloads the file $1 of the release into the temporary folder, or says why not and stops.
  fetch() {
    status=0
    curl -fsSL -o "$tmp/$1" -w '%{http_code}' "$url/$1" >"$tmp/code" 2>"$tmp/error" || status=$?
    [ "$status" -ne 0 ] || return 0
    code=$(cat "$tmp/code")
    case $code in
      404)
        die "$release has no program files for download ($1 was not found; releases before 0.25.0 have none, and a version may not exist)." "$npm_line"
        ;;
    esac
    cat "$tmp/error" >&2
    case $code in
      [45]??) die "Could not download $url/$1: GitHub answered HTTP $code." ;;
      *) die "Could not download $url/$1. Check your network connection and run the line again." ;;
    esac
  }

  system=$(uname -s)
  machine=$(uname -m)
  case $system in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    MINGW* | MSYS* | CYGWIN* | Windows*)
      die 'There is no program file for Windows. Run this line inside WSL.'
      ;;
    *) die "There is no program file for $system, only for Linux and macOS." ;;
  esac
  case $machine in
    x86_64 | amd64) arch=x64 ;;
    arm64 | aarch64) arch=arm64 ;;
    *) die "There is no program file for the processor $machine, only for x86_64 and arm64." ;;
  esac
  # A shell under Rosetta on Apple silicon says x86_64.
  if [ "$os" = darwin ] && [ "$arch" = x64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || :)" = 1 ]; then
    arch=arm64
  fi

  # Whether macOS is older than $1.$2.
  older_than() {
    [ "$major" -lt "$1" ] || { [ "$major" -eq "$1" ] && [ "$minor" -lt "$2" ]; }
  }

  # A release of the Node version has Node.js in its file, one of the Rust version has not. Only the downloaded archive
  # tells which it is, so here stop only the systems that neither one runs on.
  musl=
  if [ "$os" = linux ]; then
    case $(ldd --version 2>&1 || true) in
      *musl*)
        musl=1
        npm_line='The npm install works (it needs Node.js 22.14 or later, on Node.js 23: 23.7 or later, and GNU coreutils: apk add coreutils): npm install -g @ksproxy/cli'
        ;;
    esac
  else
    macos=$(sw_vers -productVersion)
    major=${macos%%.*}
    minor=0
    case $macos in
      *.*)
        minor=${macos#*.}
        minor=${minor%%.*}
        ;;
    esac
    if [ "$arch" = arm64 ]; then
      if older_than 11 0; then die "ksproxy needs macOS 11.0 or later, and this is macOS $macos."; fi
    elif older_than 10 12; then
      die "ksproxy needs macOS 10.12 or later, and this is macOS $macos."
    fi
  fi

  command -v curl >/dev/null 2>&1 || die 'curl is needed to download ksproxy, and it was not found.' "$npm_line"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256='sha256sum'
  elif command -v shasum >/dev/null 2>&1; then
    sha256='shasum -a 256'
  else
    die 'sha256sum or shasum is needed to check the download, and neither was found.'
  fi

  version=${KSPROXY_VERSION:-}
  version=${version#v}
  if [ -n "$version" ]; then
    release="The release v$version"
    url=https://github.com/ksproxy/cli/releases/download/v$version
  else
    release='The newest release'
    url=https://github.com/ksproxy/cli/releases/latest/download
  fi
  name=ksproxy-$os-$arch.tar.gz

  trap cleanup EXIT
  trap 'exit 129' HUP
  trap 'exit 130' INT
  trap 'exit 143' TERM
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/ksproxy-install.XXXXXX")

  printf 'Downloading %s...\n' "$name"
  fetch SHA256SUMS
  want=$(awk -v name="$name" '$2 == name { print $1; exit }' "$tmp/SHA256SUMS")
  [ -n "$want" ] || die "$release has no program file for this system: SHA256SUMS has no line for $name." "$npm_line"
  fetch "$name"
  got=$($sha256 <"$tmp/$name" | awk '{ print $1 }')
  [ "$got" = "$want" ] || die "The download of $name does not match SHA256SUMS. Nothing was changed."

  mkdir "$tmp/files"
  tar -xzf "$tmp/$name" -C "$tmp/files"

  # The limits of Node.js, checked before anything is changed.
  if [ -f "$tmp/files/LICENSE-node" ]; then
    if [ -n "$musl" ]; then
      die 'This release has no program file for Linux with musl, such as Alpine.' "$npm_line"
    fi
    if [ "$os" = darwin ] && older_than 13 5; then
      die "ksproxy needs macOS 13.5 or later, and this is macOS $macos."
    fi
  fi

  dir=${KSPROXY_INSTALL_DIR:-$HOME/.local/bin}
  mkdir -p "$dir"
  dir=$(CDPATH='' cd "$dir" && pwd)
  # A rename within the folder: a ksproxy that runs keeps its old file.
  new=$(mktemp "$dir/.ksproxy.XXXXXX")
  cp "$tmp/files/ksproxy" "$new"
  chmod 755 "$new"
  mv -f "$new" "$dir/ksproxy"
  new=

  if ! said=$("$dir/ksproxy" --version 2>"$tmp/error" </dev/null); then
    [ -z "$said" ] || printf '%s\n' "$said" >&2
    cat "$tmp/error" >&2
    library=$(sed -n 's/.*error while loading shared libraries: \([^:]*\):.*/\1/p' "$tmp/error" | head -n 1)
    case $library in
      '') die "ksproxy is in $dir, but it does not run." ;;
      libatomic.so.1)
        die "ksproxy is in $dir, but it does not run: the system library $library is missing." \
          'Install it (Debian and Ubuntu: apt-get install libatomic1; Fedora: dnf install libatomic).'
        ;;
      *) die "ksproxy is in $dir, but it does not run: the system library $library is missing. Install it." ;;
    esac
  fi
  printf 'Installed ksproxy %s in %s\n' "$said" "$dir"

  case :${PATH:-}: in
    *:"$dir":* | *:"$dir"/:*) ;;
    *)
      printf '\n%s is not on your PATH. Add this line to the startup file of your shell\n' "$dir"
      printf '(~/.zshrc, ~/.bashrc or ~/.profile), then open a new terminal:\n\n'
      printf '  export PATH="%s:$PATH"\n' "$dir"
      ;;
  esac
}

main
