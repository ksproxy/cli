#!/bin/sh
# The stand-in ssh of the tests of ksp-ssh, which is committed without the right to run.
[ -z "$KSPROXY_FAKE_NAMES" ] || { echo "-- $*"; env | sed 's/=.*//'; } >> "$KSPROXY_FAKE_NAMES"
exec /bin/sh "${0%/*}/../../../ssh/tests/common/fake-ssh.sh" "$@"
