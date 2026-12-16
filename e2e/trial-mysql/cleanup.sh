#!/bin/bash
# Removes the containers of the trial with their volumes, its network and its folder (the certificates and
# compare.json). The images stay.
set -uo pipefail
TRIAL_DIR=${TRIAL_DIR:-${TMPDIR:-/tmp}/ksproxy-trial-mysql}
docker rm -fv tr-my tr-my-exp tr-my-notls tr-ma tr-ma-exp tr-ma-notls tr-ma-plain tr-cli-mysql tr-cli-mariadb >/dev/null 2>&1
docker network rm trialnet >/dev/null 2>&1
rm -rf "$TRIAL_DIR"
echo "the trial is removed"
