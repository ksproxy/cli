#!/bin/bash
# A stand-in cqlsh for random_cassandra.rs and record.mjs. Each run keeps what it was given, byte for byte, in a folder
# run-N beside this file.
d=${0%/*}
n=1
while [ -e "$d/run-$n" ]; do n=$((n + 1)); done
r="$d/run-$n"
mkdir "$r"
printf '%s\0' "$@" > "$r/argv"
cat > "$r/stdin"
for f in *; do
  if [ -f "$f" ]; then
    printf '%s %s\n' "$(ls -ld "$f" | cut -c1-10)" "$f" >> "$r/modes"
    cp "$f" "$r/file-$f"
  fi
done
env -0 > "$r/env"
[ "$HOME" -ef . ] && : > "$r/home-is-cwd"
pwd > "$r/cwd"
if [ "$1" = --help ]; then
  echo '  --disable-history   Disable saving of history'
else
  printf 'release_version\n 5.0.0\n'
fi
