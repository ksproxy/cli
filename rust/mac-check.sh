#!/bin/sh
# Checks the Mac code on Linux: clippy for both Mac targets, warnings as errors. A check links nothing, but the build
# script of aws-lc-sys compiles C for the target, and there is no Apple compiler here: it gets one that writes empty
# object files. So this says nothing about the C code, only about ours.
#   cd rust && ./mac-check.sh
# Needs once: rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -e
here=$(pwd -P)
work="$here/target/mac-check"
mkdir -p "$work"
cat > "$work/cc" <<'CC'
#!/bin/sh
# Asked for the preprocessor, to learn which compiler this is: the one of the system answers.
for arg; do
    if [ "$arg" = -E ]; then
        for file; do :; done
        exec cc -E "$file"
    fi
done
out=
while [ $# -gt 0 ]; do
    if [ "$1" = -o ]; then out=$2; fi
    shift
done
if [ -n "$out" ]; then exec cc -c -x c /dev/null -o "$out"; fi
CC
chmod +x "$work/cc"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    name=$(echo "$target" | tr - _)
    env "CC_$name=$work/cc" "AR_$name=ar" CARGO_TARGET_DIR="$work" \
        cargo clippy --workspace --all-targets --target "$target" -q -- -D warnings
    echo "$target: clean"
done
