#!/bin/bash
# A trial on a Mac: what is there while a test hangs. Each wait of the tests ends by itself after 60 s and names its place.
cargo test -p ksp-ssh --test shared --locked --no-run 2>&1 | tail -1
B=$(ls -t target/debug/deps/shared-* | grep -v '\.d$' | head -1)
found=0
for n in $(seq 1 70); do
  "$B" > /tmp/one.txt 2>&1 &
  P=$!
  for i in $(seq 1 30); do kill -0 $P 2>/dev/null || break; sleep 1; done
  if ! kill -0 $P 2>/dev/null; then echo "HANG $n: $i s: $(grep 'test result' /tmp/one.txt)"; continue; fi
  found=$((found+1))
  echo "HANG $n: still there after 30 s: $(grep -c ' ok$' /tmp/one.txt) ok"
  ps -axo pid,ppid,pgid,stat,etime,command | grep -vE "Runner|/usr/libexec|/System/|Anka|grep" | grep -E "fake|ksp|cat|sleep|sh |shared-" | cut -c1-260 | sed 's/^/PS /'
  lsof -n -P -p $P 2>/dev/null | grep -E "PIPE|unix" | sed 's/^/TEST /'
  for c in $(pgrep -x cat) $(pgrep -x sh) $(pgrep -x sleep); do lsof -n -P -p $c 2>/dev/null | grep -vE " txt | cwd " | sed "s/^/LEFT /"; done
  wait $P
  grep -E "panicked|still waiting|test result|FAILED" /tmp/one.txt | sed 's/^/TEXT /'
  pkill -x cat; pkill -f fake-ssh
  [ $found -ge 3 ] && break
done
exit 0
