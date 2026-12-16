#!/bin/bash
# Starts the throw-away servers of the trial of the built-in MySQL client (see README.md): MySQL 8.4 and MariaDB 11.4,
# each with TLS, with an expired certificate and without TLS, a MariaDB with its defaults, and two containers with the
# programs mysql and mariadb, all on an internal Docker network with no port open to the outside.
# The certificates and the root passwords are made here at each start; the users and their passwords are made by
# lib.mjs each time a script starts. cleanup.sh removes everything but the images.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
TRIAL_DIR=${TRIAL_DIR:-${TMPDIR:-/tmp}/ksproxy-trial-mysql}
CERTS=$TRIAL_DIR/certs
NET=trialnet

if docker ps -a --format '{{.Names}}' | grep -qx 'tr-my'; then
  echo "the trial already runs; remove it with cleanup.sh first" >&2
  exit 1
fi

# The certificates: two CAs; a certificate for db.trial.test from ca1, an expired one from ca1, and one from ca2 for the
# false server in the middle; and the RSA keys of caching_sha2_password for MariaDB.
rm -rf "$CERTS"
mkdir -p "$CERTS/newcerts"
cd "$CERTS"
cat > ca.cnf <<'EOF'
[ ca ]
default_ca = trialca
[ trialca ]
dir = .
database = ./index.txt
new_certs_dir = ./newcerts
serial = ./serial
default_md = sha256
policy = anything
copy_extensions = copy
unique_subject = no
[ anything ]
commonName = supplied
[ srv ]
subjectAltName = DNS:db.trial.test
basicConstraints = CA:FALSE
keyUsage = digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
EOF
: > index.txt
echo 1000 > serial
for ca in ca1 ca2; do
  openssl req -x509 -newkey rsa:2048 -nodes -keyout $ca.key -out $ca.pem -days 30 -subj "/CN=Trial $ca root" 2>/dev/null
done
openssl req -newkey rsa:2048 -nodes -keyout server.key -out server.csr -subj /CN=db.trial.test 2>/dev/null
sign() { # ca out [options]
  local ca=$1 out=$2
  shift 2
  openssl ca -batch -config ca.cnf -cert $ca.pem -keyfile $ca.key -in server.csr -out "$out" -extensions srv -notext "$@" 2>/dev/null
}
sign ca1 server.pem -days 30
sign ca1 expired.pem -startdate 20200101000000Z -enddate 20210101000000Z
sign ca2 mitm.pem -days 30
openssl genrsa -out sha2-private.pem 2048 2>/dev/null
openssl rsa -in sha2-private.pem -pubout -out sha2-public.pem 2>/dev/null
# The servers read them as another user; they are throw-away.
chmod 644 ./*.key ./*.pem

docker network inspect $NET >/dev/null 2>&1 || docker network create --internal $NET >/dev/null

# A server whose default is latin1, that writes every statement to its general log, with LOCAL INFILE on and room
# for packets over 16 MiB. The root password goes to docker by its environment, never as an argument.
common=(--character-set-server=latin1 --collation-server=latin1_swedish_ci --local-infile=ON --max-allowed-packet=64M
  --secure-file-priv=/tmp --general-log=1 --general-log-file=/tmp/general.log --innodb-buffer-pool-size=32M)
TLS=(--ssl-ca=/certs/ca1.pem --ssl-cert=/certs/server.pem --ssl-key=/certs/server.key)
EXPIRED=(--ssl-ca=/certs/ca1.pem --ssl-cert=/certs/expired.pem --ssl-key=/certs/server.key)
SHA2=(--plugin-load-add=auth_mysql_sha2 --plugin-load-add=auth_ed25519
  --caching-sha2-password-private-key-path=/certs/sha2-private.pem --caching-sha2-password-public-key-path=/certs/sha2-public.pem)
start_my() { # name options...
  local name=$1
  shift
  MYSQL_ROOT_PASSWORD=$(openssl rand -hex 16) docker run -d --name "$name" --network $NET --memory 700m \
    -v "$CERTS:/certs:ro" -e MYSQL_ROOT_PASSWORD mysql:8.4 --performance-schema=OFF --mysql-native-password=ON "$@" >/dev/null
}
start_ma() { # name options...
  local name=$1
  shift
  MARIADB_ROOT_PASSWORD=$(openssl rand -hex 16) docker run -d --name "$name" --network $NET --memory 500m \
    -v "$CERTS:/certs:ro" -e MARIADB_ROOT_PASSWORD mariadb:11.4 "${SHA2[@]}" "$@" >/dev/null
}
start_my tr-my "${common[@]}" "${TLS[@]}"
start_my tr-my-exp "${common[@]}" "${EXPIRED[@]}"
start_my tr-my-notls "${common[@]}" --tls-version=
start_ma tr-ma --skip-character-set-client-handshake "${common[@]}" "${TLS[@]}"
start_ma tr-ma-exp --skip-character-set-client-handshake "${common[@]}" "${EXPIRED[@]}"
start_ma tr-ma-notls --skip-character-set-client-handshake "${common[@]}" --skip-ssl
start_ma tr-ma-plain --innodb-buffer-pool-size=32M
for image in mysql:8.4 mariadb:11.4; do
  docker run -d --name "tr-cli-${image%%:*}" --network $NET -v "$CERTS:/certs:ro" --entrypoint sleep "$image" infinity >/dev/null
done

# Each server answers on its port only once its first start is done; then the tables of the trial go in.
ready() { # name
  local admin=mysqladmin
  [[ $1 == tr-ma* ]] && admin='mariadb-admin --skip-ssl'
  for _ in $(seq 1 90); do
    if docker exec "$1" $admin ping -h127.0.0.1 --silent >/dev/null 2>&1; then return 0; fi
    sleep 2
  done
  echo "$1 did not start" >&2
  docker logs --tail 20 "$1" >&2
  return 1
}
for name in tr-my tr-my-exp tr-my-notls tr-ma tr-ma-exp tr-ma-notls tr-ma-plain; do
  ready $name
  if [[ $name == tr-ma* ]]; then
    root='MYSQL_PWD="$MARIADB_ROOT_PASSWORD" exec mariadb --skip-ssl -uroot --default-character-set=utf8mb4'
  else
    root='MYSQL_PWD="$MYSQL_ROOT_PASSWORD" exec mysql -uroot --default-character-set=utf8mb4'
  fi
  docker exec -i $name sh -c "$root" < "$HERE/data.sql"
  echo "$name ready"
done
