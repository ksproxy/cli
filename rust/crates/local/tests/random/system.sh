#!/bin/sh
# Makes random calls on this machine with Node, for its own system, and compares the port with them. It holds only on
# the machine that runs it. NODE_BIN: the program of Node.
set -e
cd "$(dirname "$0")/../../../.."
node=${NODE_BIN:-node}
system=$("$node" -p process.platform)
made=$(mktemp -d)
for seed in 1 2 3 4; do
    KSPROXY_PLATFORM="$system" "$node" crates/local/tests/random/make.mjs "$made/$seed.jsonl" "$system-$seed" 6000
done
KSPROXY_RANDOM="$made" cargo test --locked -p ksp-local --test random -- --nocapture
