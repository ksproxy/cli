#!/bin/bash
# Makes every secret of one e2e run in the volume at /secrets, one folder per container, each mounted only into its
# own container: ssh keys and host keys, database passwords, a CA, a certificate for each https or TLS server, bearer
# tokens, the users of Redis and RabbitMQ with hashed passwords, the passwords of Elasticsearch, the users of Kafka
# with their client files, and the tokens of the stand-in gh. Nothing is kept between runs: scripts/e2e.sh removes the
# volume at the end. runner/secrets.json lists every value, so that the driver can show that none of them leaks.
set -euo pipefail
umask 077

out=/secrets
work=$(mktemp -d)
for dir in runner web1 app1 db inner-db mcp-remote crm-db cassandra cache mongo inner-mongo mq grafana es kafka oracle mssql mssql-forced; do
  mkdir -p "$out/$dir"
done

key() {
  ssh-keygen -q -t ed25519 -N '' -C "$2" -f "$work/$1"
}
key runner_key e2e-runner
key app_key e2e-app
key wrong_key e2e-wrong
key fwd_key e2e-fwd
key jmp_key e2e-jmp
key web1_host web1
key app1_host app1

cp "$work/runner_key" "$out/runner/id_ed25519"
echo "web1 $(cut -d' ' -f1,2 "$work/web1_host.pub")" > "$out/runner/known_hosts"
cp "$work/web1_host" "$out/web1/host_key"
cp "$work/runner_key.pub" "$out/web1/authorized_keys"
cp "$work/app_key" "$out/web1/app_key"
# A key on web1 that app1 does not accept: the jump of the tunnel pg-badkey (e2e/driver/tunnels.js) names it.
cp "$work/wrong_key" "$out/web1/wrong_key"
echo "app1 $(cut -d' ' -f1,2 "$work/app1_host.pub")" > "$out/web1/known_hosts"
# The runner knows the host key of app1 too: the ssh target app1-pw reaches it with a ProxyJump through web1, and a
# password is given only to a server whose host key ssh has checked (e2e/driver/ssh-password.js).
echo "app1 $(cut -d' ' -f1,2 "$work/app1_host.pub")" >> "$out/runner/known_hosts"
cp "$work/app1_host" "$out/app1/host_key"
cp "$work/app_key.pub" "$out/app1/authorized_keys"

# The key of the runner also opens the login jumper on web1, the only login there that may forward a stream, and only to
# app1:22 (start.sh): the ProxyJump of the ssh target app1-pw.
cp "$work/runner_key.pub" "$out/web1/jump_authorized_keys"

# The two lines of docs/TUNNELS.md, "Keys limited on the servers", on web1 (e2e/driver/tunnels.js). Without jumps: the
# key of the login fwd, the only one that may forward on web1 (start.sh), may open a stream to grafana:443 only and
# run no command. With jumps: a second key of ops runs one forced command, the exact jump text that ksproxy sends for
# the route of gf-forced (the jump of the tunnels to app1, then -W grafana:443).
cp "$work/fwd_key" "$out/runner/fwd_key"
echo "restrict,port-forwarding,permitopen=\"grafana:443\",command=\"/bin/false\" $(cut -d' ' -f1,2 "$work/fwd_key.pub") ksproxy" \
  > "$out/web1/fwd_authorized_keys"
cp "$work/jmp_key" "$out/runner/jmp_key"
forced='ssh -T -e none -o BatchMode=yes -i /home/ops/.ssh/app_key -o LogLevel=ERROR -o ConnectTimeout=10 -W grafana:443 opsuser@app1'
echo "restrict,command=\"$forced\" $(cut -d' ' -f1,2 "$work/jmp_key.pub") ksproxy" >> "$out/web1/authorized_keys"
# The driver checks that it is the text that ksproxy sends.
printf '%s' "$forced" > "$out/runner/jmp_forced_command"

# secret gives a new secret value; put writes a value to each of the files named after it.
secret() {
  openssl rand -hex 20
}
put() {
  local value=$1
  shift
  for file in "$@"; do
    printf '%s' "$value" > "$out/$file"
  done
}

# PostgreSQL.
put "$(secret)" db/postgres_password
ro=$(secret)
rw=$(secret)
put "$ro" db/agent_ro_password runner/shop_db_password
put "$rw" db/agent_rw_password runner/shop_db_rw_password
# inner-db, the PostgreSQL that only app1 reaches (the service tunnels): the same two logins as db, its own superuser.
put "$(secret)" inner-db/postgres_password
put "$ro" inner-db/agent_ro_password
put "$rw" inner-db/agent_rw_password

# The connection strings of the targets with uriEnv (docs/kinds/postgres.md), and the user names of the targets with
# userEnv. They hold the same passwords as the targets with a written address.
put "postgres://agent_ro:$ro@db:5432/shop" runner/shop_db_uri
put "postgres://agent_ro:$ro@inner-db:5432/shop" runner/shop_inner_db_uri
put agent_ro runner/shop_db_user

# The saved ssh passwords (docs/kinds/ssh.md): the login pwuser has a password on web1 and another one on app1, and
# nothing else (start.sh sets it and allows a password for that login only). The runner gets both, and a third value that
# no server holds, for the wrong password case (e2e/driver/ssh-password.js).
put "$(secret)" web1/password runner/web1_password
put "$(secret)" app1/password runner/app1_password
put "$(secret)" runner/web1_wrong_password

# MariaDB: root only from inside its container, and the two logins of the mysql examples.
put "$(secret)" crm-db/root_password
put "$(secret)" crm-db/agent_ro_password
cp "$out/crm-db/agent_ro_password" "$out/runner/crm_db_password"
put "$(secret)" crm-db/agent_rw_password
cp "$out/crm-db/agent_rw_password" "$out/runner/crm_db_rw_password"
# tunnel_ro, the login of the tunnelled target my-tunnel only, so that its connections are told apart in the log.
put "$(secret)" crm-db/tunnel_ro_password
cp "$out/crm-db/tunnel_ro_password" "$out/runner/crm_db_tunnel_password"
put "mysql://agent_ro:$(cat "$out/crm-db/agent_ro_password")@crm-db:3306/crm" runner/crm_db_uri
put agent_ro runner/crm_db_user

# Cassandra: the two roles of the e2e tests (e2e/images/cassandra/start.sh).
put "$(secret)" cassandra/agent_ro_password
cp "$out/cassandra/agent_ro_password" "$out/runner/events_db_password"
put "$(secret)" cassandra/agent_rw_password
cp "$out/cassandra/agent_rw_password" "$out/runner/events_db_rw_password"

# MongoDB: root for the image's setup, and the two users of the mongodb examples, given to the runner as
# connection strings.
put "$(secret)" mongo/root_password
mongo_ro=$(secret)
mongo_rw=$(secret)
put "$mongo_ro" mongo/agent_ro_password
put "$mongo_rw" mongo/agent_rw_password
put "mongodb://agent_ro:$mongo_ro@mongo:27017/shop" runner/orders_mongo_uri
put "mongodb://agent_rw:$mongo_rw@mongo:27017/shop" runner/orders_mongo_rw_uri
# inner-mongo, the MongoDB that only app1 reaches (the service tunnels): the same two users as mongo, its own root.
put "$(secret)" inner-mongo/root_password
put "$mongo_ro" inner-mongo/agent_ro_password
put "$mongo_rw" inner-mongo/agent_rw_password
put "mongodb://agent_ro:$mongo_ro@inner-mongo:27017/shop" runner/orders_mongo_tunnel_uri

# Redis: the two ACL users of the redis examples, with the commands of their rules and PING, which ksproxy
# doctor sends (docs/DOCTOR.md). The server gets only the SHA-256 of each password.
cache_ro=$(secret)
cache_ops=$(secret)
put e2e-cache-reader runner/redis_user
put "$cache_ro" runner/redis_password
put "rediss://e2e-cache-reader:$cache_ro@cache:6380/0" runner/cache_uri
put e2e-cache-ops runner/redis_ops_user
put "$cache_ops" runner/redis_ops_password
sha256() {
  printf '%s' "$1" | openssl dgst -sha256 -r | cut -d' ' -f1
}
{
  echo 'user default off resetpass resetkeys resetchannels -@all'
  echo "user e2e-cache-reader on #$(sha256 "$cache_ro") resetkeys ~session:* resetchannels -@all +get +ttl +hgetall +scan +info +ping"
  echo "user e2e-cache-ops on #$(sha256 "$cache_ops") resetkeys %R~* ~cache:page:* ~feature:new-checkout resetchannels -@all +get +ttl +del +set +ping"
} > "$out/cache/users.acl"

# RabbitMQ: the two users of the rabbitmq examples, and e2e-seed, which publishes the seed messages from
# inside its container. The definitions hold the hashes of the passwords.
put e2e-mq-reader runner/mq_user
put "$(secret)" runner/mq_password
put e2e-mq-ops runner/mq_ops_user
put "$(secret)" runner/mq_ops_password
put "$(secret)" mq/seed_password
node /opt/ksproxy/e2e/setup/mq-definitions.js "$out/mq/definitions.json" "$out/runner/mq_password" \
  "$out/runner/mq_ops_password" "$out/mq/seed_password"

# The stand-in Grafana API: a token that may read, and one that may also add annotations.
put "$(secret)" grafana/viewer_token runner/grafana_token
put "$(secret)" grafana/editor_token runner/grafana_notes_token
# The target gf-wide: its token (sent after the word Token, and read like the viewer's) and its two secret headers.
put "$(secret)" grafana/wide_token runner/grafana_wide_token
put "$(secret)" grafana/team_key runner/grafana_team_key
put "$(secret)" grafana/org_key runner/grafana_org_key

# Elasticsearch: the password of elastic, which only the seed of its container uses, and the user of the target
# search-rw. The API key of es-logs is made by Elasticsearch at each run (e2e/images/es/start.sh).
put "$(secret)" es/elastic_password
put e2e-search runner/es_search_user
put "$(secret)" es/search_password runner/es_search_password

# Kafka: admin, the broker's own user, which only the broker and its seed use, on its loopback listeners; and the two
# users of the kafka examples, each with the client file that the examples name, over SASL_SSL with the CA of the run.
put "$(secret)" kafka/admin_password
kafka_reader=$(secret)
kafka_ops=$(secret)
put "$kafka_reader" kafka/reader_password
put "$kafka_ops" kafka/ops_password
client_file() {
  local plain='org.apache.kafka.common.security.plain.PlainLoginModule required'
  printf '%s\n' 'security.protocol=SASL_SSL' 'sasl.mechanism=PLAIN' \
    "sasl.jaas.config=$plain username=\"$2\" password=\"$3\";" \
    'ssl.truststore.type=PEM' 'ssl.truststore.location=/secrets/ca.crt' > "$out/runner/$1"
}
client_file kafka-read.properties e2e-kafka-reader "$kafka_reader"
client_file kafka-ops.properties e2e-kafka-ops "$kafka_ops"

# The command examples: the GitHub tokens of the two targets. The stand-in gh reads them to say which one it got.
put "$(secret)" runner/gh_read_token
put "$(secret)" runner/gh_triage_token

# Oracle: the two logins of the oracle examples, and the password of its wallet file.
put "$(secret)" oracle/agent_ro_password
cp "$out/oracle/agent_ro_password" "$out/runner/erp_db_password"
put "$(secret)" oracle/agent_rw_password
cp "$out/oracle/agent_rw_password" "$out/runner/erp_db_rw_password"
put "$(secret)" oracle/wallet_password

# SQL Server (group m): sa, which only the seed of each server uses, the logins of the targets, the login of
# test/mssql-server.test.js and a value that no server holds. SQL Server wants three kinds of characters in a password.
strong() {
  printf 'Aa1-%s' "$(secret)"
}
put "$(strong)" mssql/sa_password mssql-forced/sa_password
put "$(strong)" mssql/ro_password mssql-forced/ro_password runner/mssql_ro_password
put "$(strong)" mssql/rw_password mssql-forced/rw_password runner/mssql_rw_password
put "$(strong)" mssql/test_password mssql-forced/test_password runner/mssql_test_password
put "$(strong)" runner/mssql_wrong_password

# A CA of this run, which only the runner and the servers that check it trust, and a certificate for each server name
# that is reached over https or TLS: also PostgreSQL (db and inner-db) and MariaDB (crm-db), whose targets check it
# with caFile.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj '/CN=ksproxy e2e CA' \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign \
  -keyout "$work/ca.key" -out "$work/ca.crt" 2>/dev/null
# cert NAME [rsa]: an EC key, or with rsa an RSA key, which SQL Server needs.
cert() {
  local key=(ec -pkeyopt ec_paramgen_curve:P-256) usage=digitalSignature
  if [ "${2:-}" = rsa ]; then
    key=(rsa:2048)
    usage=digitalSignature,keyEncipherment
  fi
  openssl req -newkey "${key[@]}" -nodes -subj "/CN=$1" \
    -keyout "$work/$1.key" -out "$work/$1.csr" 2>/dev/null
  printf '%s\n' "subjectAltName=DNS:$1" 'basicConstraints=critical,CA:FALSE' \
    "keyUsage=critical,$usage" 'extendedKeyUsage=serverAuth' > "$work/$1.ext"
  openssl x509 -req -in "$work/$1.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" -CAcreateserial -days 2 \
    -extfile "$work/$1.ext" -out "$work/$1.crt" 2>/dev/null
  cp "$work/$1.crt" "$out/$1/server.crt"
  cp "$work/$1.key" "$out/$1/server.key"
}
for name in mcp-remote cache mq grafana es kafka db inner-db crm-db cassandra; do
  cert "$name"
done
for name in mssql mssql-forced; do
  cert "$name" rsa
done
cp "$work/ca.crt" "$out/runner/ca.crt"
# The certificate of the Oracle listener, with an RSA key, in the PKCS#12 file that the database makes its wallet of; and
# a CA that signed none of the certificates, which must not verify it.
openssl req -newkey rsa:2048 -nodes -subj '/CN=oracle' -keyout "$work/oracle.key" -out "$work/oracle.csr" 2>/dev/null
printf '%s\n' 'subjectAltName=DNS:oracle' 'basicConstraints=critical,CA:FALSE' \
  'keyUsage=critical,digitalSignature,keyEncipherment' 'extendedKeyUsage=serverAuth' > "$work/oracle.ext"
openssl x509 -req -in "$work/oracle.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" -CAcreateserial -days 2 \
  -extfile "$work/oracle.ext" -out "$work/oracle.crt" 2>/dev/null
openssl pkcs12 -export -inkey "$work/oracle.key" -in "$work/oracle.crt" -certfile "$work/ca.crt" \
  -passout "file:$out/oracle/wallet_password" -out "$out/oracle/ewallet.p12"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj '/CN=another CA' \
  -addext basicConstraints=critical,CA:TRUE -keyout "$work/other-ca.key" -out "$out/runner/other-ca.crt" 2>/dev/null
# A CA that signed nothing, for the target ms-bad-ca.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj '/CN=other CA' -addext basicConstraints=critical,CA:TRUE \
  -keyout "$work/other_ca.key" -out "$out/runner/other_ca.crt" 2>/dev/null
cp "$work/ca.crt" "$out/cache/ca.crt"
cp "$work/ca.crt" "$out/mq/ca.crt"
cp "$work/ca.crt" "$out/es/ca.crt"
# A CA of no server, for the check that a wrong caFile is refused.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj '/CN=ksproxy e2e other CA' \
  -addext basicConstraints=critical,CA:TRUE -keyout "$work/other-ca.key" -out "$out/runner/other-ca.crt" 2>/dev/null
put "$(secret)" mcp-remote/token
cp "$out/mcp-remote/token" "$out/runner/mcp_token"
# The key that the target gateway-mcp sends in the header X-Gateway-Key in place of the bearer token.
put "$(secret)" mcp-remote/gateway_key runner/mcp_gateway_key

# Every secret value of the run. A private key is listed by the lines of its base64 body.
node /opt/ksproxy/e2e/setup/list-secrets.js "$out/runner/secrets.json" \
  "postgres password=$out/db/postgres_password" "agent_ro password=$out/db/agent_ro_password" \
  "agent_rw password=$out/db/agent_rw_password" "mcp token=$out/runner/mcp_token" \
  "mariadb root password=$out/crm-db/root_password" "mariadb agent_ro password=$out/crm-db/agent_ro_password" \
  "mariadb agent_rw password=$out/crm-db/agent_rw_password" "mariadb tunnel_ro password=$out/crm-db/tunnel_ro_password" \
  "mongo root password=$out/mongo/root_password" "inner-db postgres password=$out/inner-db/postgres_password" \
  "inner-mongo root password=$out/inner-mongo/root_password" "wrong key=$work/wrong_key" "inner-db key=$work/inner-db.key" \
  "mongo agent_ro password=$out/mongo/agent_ro_password" "mongo agent_rw password=$out/mongo/agent_rw_password" \
  "shop db string=$out/runner/shop_db_uri" "shop inner db string=$out/runner/shop_inner_db_uri" \
  "crm db string=$out/runner/crm_db_uri" "cache string=$out/runner/cache_uri" \
  "redis reader password=$out/runner/redis_password" "redis ops password=$out/runner/redis_ops_password" \
  "rabbitmq reader password=$out/runner/mq_password" "rabbitmq ops password=$out/runner/mq_ops_password" \
  "rabbitmq seed password=$out/mq/seed_password" "grafana viewer token=$out/grafana/viewer_token" \
  "grafana editor token=$out/grafana/editor_token" "grafana wide token=$out/grafana/wide_token" \
  "grafana team key=$out/grafana/team_key" "grafana org key=$out/grafana/org_key" \
  "mcp gateway key=$out/mcp-remote/gateway_key" "elastic password=$out/es/elastic_password" \
  "es search password=$out/es/search_password" "kafka admin password=$out/kafka/admin_password" \
  "kafka reader password=$out/kafka/reader_password" "kafka ops password=$out/kafka/ops_password" \
  "cassandra agent_ro password=$out/runner/events_db_password" "cassandra agent_rw password=$out/runner/events_db_rw_password" \
  "cassandra key=$work/cassandra.key" \
  "gh read token=$out/runner/gh_read_token" "gh triage token=$out/runner/gh_triage_token" \
  "web1 login password=$out/runner/web1_password" "app1 login password=$out/runner/app1_password" \
  "wrong login password=$out/runner/web1_wrong_password" \
  "runner key=$work/runner_key" "app key=$work/app_key" "fwd key=$work/fwd_key" "jmp key=$work/jmp_key" "web1 host key=$work/web1_host" \
  "app1 host key=$work/app1_host" "CA key=$work/ca.key" "mcp-remote key=$work/mcp-remote.key" \
  "cache key=$work/cache.key" "mq key=$work/mq.key" "grafana key=$work/grafana.key" "es key=$work/es.key" \
  "kafka key=$work/kafka.key" "db key=$work/db.key" "crm-db key=$work/crm-db.key" \
  "oracle agent_ro password=$out/oracle/agent_ro_password" "oracle agent_rw password=$out/oracle/agent_rw_password" \
  "oracle wallet password=$out/oracle/wallet_password" "oracle key=$work/oracle.key" \
  "mssql sa password=$out/mssql/sa_password" "mssql agent_ro password=$out/runner/mssql_ro_password" \
  "mssql agent_rw password=$out/runner/mssql_rw_password" "mssql agent_test password=$out/runner/mssql_test_password" \
  "mssql wrong password=$out/runner/mssql_wrong_password" "mssql key=$work/mssql.key" "mssql-forced key=$work/mssql-forced.key"

# Each folder belongs to the user that reads it: node (1000) in the runner, mcp-remote and grafana, elasticsearch (1000)
# in es, and appuser (1000) in kafka; postgres, mysql, cassandra, mongodb and rabbitmq (999) in db, inner-db, crm-db, mongo,
# inner-mongo and mq; redis
# (999, group 1000) in cache; oracle (54321) in oracle; mssql (10001) in mssql and mssql-forced; root on the ssh
# servers, which copy their files into place.
chown -R 1000:1000 "$out/runner" "$out/mcp-remote" "$out/grafana" "$out/es" "$out/kafka"
chown -R 999:999 "$out/db" "$out/inner-db" "$out/crm-db" "$out/cassandra" "$out/mongo" "$out/inner-mongo" "$out/mq"
chown -R 999:1000 "$out/cache"
chown -R 54321:54321 "$out/oracle"
chown -R 10001:0 "$out/mssql" "$out/mssql-forced"
chmod 0700 "$out"/*
echo "secrets made"
