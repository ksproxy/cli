#!/bin/sh
# A stand-in for kubectl: the test program itself, which acts as `kubectl proxy` (tests/cluster.rs). Its command line
# then holds " proxy " as that of kubectl does.
exec "$KSP_EXE" --quiet --exact fake_kubectl --nocapture -- "$@"
