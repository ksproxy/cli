#!/bin/bash
# A trial: how long a new connection takes once one of sixteen has left, the whole file many times.
cargo test -p ksp-ssh --test stream --locked --no-run || exit 1
for n in $(seq 40); do
  cargo test -q -p ksp-ssh --test stream --locked -- --nocapture 2>&1 | grep -E "^PLACE|PLACE refused|test result|panicked|left:|right:"
done
