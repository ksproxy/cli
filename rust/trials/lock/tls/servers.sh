#!/usr/bin/env bash
# Starts the servers of e2e/ that ksproxy itself speaks TLS to, and Kafka, and connects Node and rustls to each from the
# host. The images are those of scripts/e2e.sh. Usage: servers.sh TLS-PROGRAM. Needs Docker with compose, and node.
set -euo pipefail
program=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
work=$(mktemp -d)
# The empty CA file lies in a build context, as in scripts/e2e.sh: Compose lets a build read only those.
export E2E_PROGRAM_DIR="$work/program" E2E_BUILD_CA="$work/program/build_ca" E2E_K3S_IMAGES="$work"
mkdir "$E2E_PROGRAM_DIR"
: >"$E2E_BUILD_CA"
compose=(docker compose --project-name ksproxy-tls --file "$root/e2e/compose.yaml" --profile a --profile b)
finish() {
  "${compose[@]}" down --volumes --remove-orphans --timeout 5 >/dev/null 2>&1 || true
  rm -rf -- "$work"
}
trap finish EXIT
services=(cache mq grafana mcp-remote es kafka)
"${compose[@]}" build make-secrets cache mq grafana es kafka
"${compose[@]}" up --detach --wait --wait-timeout 240 --no-build --pull never "${services[@]}" || {
  "${compose[@]}" ps --all
  "${compose[@]}" logs --tail 40
  exit 1
}
"${compose[@]}" exec -T mq cat /secrets/ca.crt >"$work/ca.crt"
"$program" offers aws >/dev/null
node --version
for entry in cache:6380 mq:15671 grafana:443 mcp-remote:8443 es:9200 kafka:9093; do
  service=${entry%:*}
  id=$("${compose[@]}" ps --quiet "$service")
  address=$(docker inspect --format '{{(index .NetworkSettings.Networks "ksproxy-tls_front").IPAddress}}' "$id"):${entry#*:}
  echo "== $entry"
  echo "node     $(node "$here/node-probe.mjs" "$address" "$service" "$work/ca.crt")"
  for part in ring aws; do
    echo "rustls $part $("$program" connect "$part" "$address" "$service" "$work/ca.crt")"
  done
  echo "wrong name $("$program" connect aws "$address" other "$work/ca.crt")"
  echo "without CA $("$program" connect aws "$address" "$service" -)"
done
