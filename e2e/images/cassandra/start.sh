#!/bin/bash
# Starts Cassandra with the key and certificate of the run, then seeds it once the superuser can log in: the keyspace
# events with the table clicks, agent_ro, which may read it, and agent_rw, which may also change it. /tmp/seeded says
# that the server is ready (the health check of compose.yaml).
set -euo pipefail

cat /secrets/server.key /secrets/server.crt > /tmp/server.pem
chown cassandra /tmp/server.pem
chmod 0400 /tmp/server.pem

docker-entrypoint.sh cassandra -f &
server=$!
trap 'kill "$server" 2>/dev/null; wait "$server"' TERM INT

login=(cqlsh -u cassandra -p cassandra)
until "${login[@]}" -e 'describe keyspaces' >/dev/null 2>&1; do
  kill -0 "$server"
  sleep 2
done
ro=$(cat /secrets/agent_ro_password)
rw=$(cat /secrets/agent_rw_password)
"${login[@]}" <<CQL
create keyspace events with replication = {'class': 'SimpleStrategy', 'replication_factor': 1};
create table events.clicks (day text, n int, seen boolean, primary key (day, n));
insert into events.clicks (day, n, seen) values ('2026-12-24', 1, false);
insert into events.clicks (day, n, seen) values ('2026-12-24', 2, false);
create role agent_ro with password = '$ro' and login = true;
create role agent_rw with password = '$rw' and login = true;
grant select on keyspace events to agent_ro;
grant select on keyspace events to agent_rw;
grant modify on keyspace events to agent_rw;
CQL
touch /tmp/seeded
wait "$server"
