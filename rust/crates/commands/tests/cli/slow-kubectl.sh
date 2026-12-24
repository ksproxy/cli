#!/bin/sh
# A kubectl that says it started and then never answers.
[ -z "$KSPROXY_FAKE_STARTED" ] || echo > "$KSPROXY_FAKE_STARTED"
exec sleep 40
