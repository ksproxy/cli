#!/bin/bash
# A trial on a Mac: what is there while the test hangs.
T=runs_and_streams_with_jumps_share_the_places
cargo test -p ksp-ssh --test shared --locked --no-run 2>&1 | tail -1
B=$(ls -t target/debug/deps/shared-* | grep -v '\.d$' | head -1)
for n in $(seq 1 14); do
  RUST_BACKTRACE=1 "$B" > /tmp/one.txt 2>&1 &
  P=$!
  for i in $(seq 1 40); do kill -0 $P 2>/dev/null || break; sleep 1; done
  if ! kill -0 $P 2>/dev/null; then echo "HANG $n: ended after about $i s: $(grep 'test result' /tmp/one.txt)"; continue; fi
  echo "HANG $n: still there after 40 s: $(grep -c ' ok$' /tmp/one.txt) ok; $(grep 'running for' /tmp/one.txt)"
  grep -oE "^test [a-z_0-9]+" /tmp/one.txt | sort > /tmp/done.txt; "$B" --list | sed -n "s/^\(.*\): test$/test \1/p" | sort | comm -13 /tmp/done.txt - | sed "s/^/OPEN /"
  ps -axo pid,ppid,pgid,sess,stat,etime,command | grep -vE "Runner|/usr/libexec|/System/|grep" | grep -E "fake|ssh|cat|sleep|sh |shared-" | cut -c1-260 | sed 's/^/PS /'
  lsof -p $P 2>/dev/null | grep -E "PIPE|unix|KQUEUE" | sed 's/^/LSOF /'
  for c in $(pgrep -P $P); do lsof -p $c 2>/dev/null | grep -E "PIPE|unix" | sed "s/^/CHILD /"; done
  sample $P 2 2>/dev/null | grep -E "shared|ksp" | head -30 | cut -c1-220 | sed 's/^/STACK /'
  kill -9 $P; pkill -f fake-ssh
done
