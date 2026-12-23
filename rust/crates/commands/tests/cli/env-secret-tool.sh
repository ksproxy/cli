#!/bin/sh
# The keychain program of a test of `ksproxy secrets`: it notes the names of its environment, then runs the stand-in of
# the part secrets. A committed file, so that no test runs a program that it has just written.
{ echo --; env | sed 's/=.*//'; } >> "$FAKE_KEYCHAIN/env"
exec "$(dirname "$0")/../../../secrets/tests/cases/fake-secret-tool.sh" "$@"
