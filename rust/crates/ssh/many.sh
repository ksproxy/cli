#!/bin/bash
# A trial: the unit tests and the two files of the streams 40 times.
cargo test -p ksp-ssh --lib --test stream --test shared --locked --no-run || exit 1
failed=0
for n in $(seq 40); do
  cargo test -q -p ksp-ssh --lib --test stream --test shared --locked --no-fail-fast > out.txt 2>&1 || { failed=$((failed + 1)); echo "MANY run $n failed"; grep -E "FAILED|panicked|left:|right:|the " out.txt | head -20; }
done
echo "MANY 40 runs, $failed failed"
[ "$failed" = 0 ]
