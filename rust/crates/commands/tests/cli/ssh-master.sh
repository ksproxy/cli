#!/bin/sh
# The stand-in ssh of the tests of ksp-ssh, which is committed without the right to run.
exec /bin/sh "${0%/*}/../../../ssh/tests/common/fake-ssh.sh" "$@"
