#!/bin/sh
# changed.sh WORK-DIR: builds the trial with the changed regress. It takes regress 0.12.0 from the crates that cargo
# has fetched, puts tools/regress-0.12.0.patch on a copy, and builds a copy of the trial with it, so that Cargo.lock
# here keeps the released one. The program is WORK-DIR/target/release/ksproxy-regex-trial.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
work=$(cd "$1" && pwd)
(cd "$here" && cargo fetch --locked)
rm -rf "$work/regress" "$work/trial"
cp -r "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/regress-0.12.0 "$work/regress"
patch -d "$work/regress" -p1 < "$here/tools/regress-0.12.0.patch"
mkdir "$work/trial"
cp -r "$here/src" "$here/Cargo.toml" "$here/Cargo.lock" "$work/trial/"
cd "$work/trial"
CARGO_TARGET_DIR=$work/target cargo build --release --features steps --config "patch.crates-io.regress.path=\"$work/regress\""
