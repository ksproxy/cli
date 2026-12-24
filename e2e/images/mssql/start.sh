#!/bin/bash
# Writes the TLS settings of this run (E2E_FORCE_ENCRYPTION=1 demands encryption), starts SQL Server with the password
# of sa from the secrets, makes the database and the logins of seed.sql, then marks the server as ready.
set -euo pipefail

cat > /var/opt/mssql/mssql.conf <<CONF
[network]
tlscert = /secrets/server.crt
tlskey = /secrets/server.key
tlsprotocols = 1.2
forceencryption = ${E2E_FORCE_ENCRYPTION:-0}
CONF
MSSQL_SA_PASSWORD=$(cat /secrets/sa_password)
export MSSQL_SA_PASSWORD
/opt/mssql/bin/sqlservr &
server=$!
export SQLCMDPASSWORD=$MSSQL_SA_PASSWORD
client=(/opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -C -b -l 2)
until "${client[@]}" -Q "select 1" >/dev/null 2>&1; do
  kill -0 "$server"
  sleep 2
done
"${client[@]}" -v ro="$(cat /secrets/ro_password)" rw="$(cat /secrets/rw_password)" test="$(cat /secrets/test_password)" -i /opt/e2e/seed.sql
touch /tmp/seeded
wait "$server"
