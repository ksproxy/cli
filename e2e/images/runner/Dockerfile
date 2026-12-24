# The image of the runner, which runs ksproxy and the driver, and of the one-shot service make-secrets, the second
# client (peer) and the remote MCP server. Built from the repository root (see compose.yaml). Downloads happen here, at
# build: postgresql-client-17 from apt.postgresql.org, @modelcontextprotocol/server-everything with its dependencies,
# mariadb-client, openjdk-17-jre-headless, python3-venv, sqlite3 and libaio1 from Debian, cqlsh from PyPI, and Oracle
# Instant Client from Oracle. mongosh is copied from the image mongo:7, the Kafka command-line clients from the image
# apache/kafka, and kubectl from the image rancher/k3s.

# The signing key of apt.postgresql.org, as the postgres image already holds it.
FROM postgres:17-bookworm AS pgdg

# The Kafka clients: their scripts, their libraries and the log settings of the tools. They need Java 17 or later.
FROM apache/kafka:4.4.0 AS kafka

# The client of the kubernetes kind: k3s is one program that runs as kubectl when it is called by that name. The same
# version as the cluster in e2e/images/k3s.
FROM rancher/k3s:v1.37.2-k3s1 AS k3s

# Debian 12 (bookworm), named so that its mariadb-client stays 10.11: the checks of "tls": "verify" without caFile
# rely on it, as a MariaDB client of 11.4 or later accepts a certificate it cannot check when the password is right.
# The bookworm-pgdg line of psql and openjdk-17-jre-headless, which Debian 13 does not have, need Debian 12 too.
FROM node:24-bookworm

COPY --from=pgdg /usr/local/share/keyrings/postgres.gpg.asc /usr/local/share/keyrings/postgres.gpg.asc

# node:24-bookworm already has openssh-client, openssl, script (util-linux) and ca-certificates. Its libpq-dev is
# pinned to the libpq of Debian, which postgresql-client-17 replaces, so it goes first. apt checks every package
# against the key, so the repository is read over plain http, as the postgres image does.
RUN set -eux; \
    echo 'deb [signed-by=/usr/local/share/keyrings/postgres.gpg.asc] http://apt.postgresql.org/pub/repos/apt bookworm-pgdg main' \
      > /etc/apt/sources.list.d/pgdg.list; \
    apt-get purge -y libpq-dev; \
    apt-get update; \
    apt-get install -y --no-install-recommends postgresql-client-17; \
    rm -rf /var/lib/apt/lists/*; \
    install -d -o node -g node -m 0700 /handoff /home/node/.ssh /home/node/out

# The MCP server, in the npx cache of the user node, so that npx runs it later with npm_config_offline=true and no
# network. It is started once here with the same words as in the inventory, so that the cache holds what that npx
# looks up; the server stops when its input ends. The build secret build_ca is the CA file of a proxy that replaces
# TLS certificates (scripts/e2e.sh passes NODE_EXTRA_CA_CERTS of the host, or an empty file); it is used for this
# download only and is not kept in the image.
USER node
ENV npm_config_update_notifier=false npm_config_fund=false npm_config_audit=false
RUN --mount=type=secret,id=build_ca,uid=1000 \
    if [ -s /run/secrets/build_ca ]; then export NODE_EXTRA_CA_CERTS=/run/secrets/build_ca; fi; \
    npx -y @modelcontextprotocol/server-everything@2.3.1 stdio </dev/null

COPY --chown=root:root e2e/images/runner/user-config /home/node/.ssh/config

# The clients of the mysql and mongodb kinds: mariadb-client of Debian, which has the programs mariadb and mysql, and
# mongosh, one program that needs no other file. They come after the layers above, so that a change here keeps those.
USER root
RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends mariadb-client; \
    rm -rf /var/lib/apt/lists/*
COPY --from=mongo:7 /usr/bin/mongosh /usr/local/bin/mongosh

# The client of the cassandra kind: cqlsh of Apache Cassandra from PyPI, in a venv of its own, on the Python of Debian.
RUN --mount=type=secret,id=build_ca \
    set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends python3-venv; \
    rm -rf /var/lib/apt/lists/*; \
    python3 -m venv /opt/cqlsh; \
    if [ -s /run/secrets/build_ca ]; then export PIP_CERT=/run/secrets/build_ca; fi; \
    /opt/cqlsh/bin/pip install --no-cache-dir cqlsh==6.2.2; \
    ln -s /opt/cqlsh/bin/cqlsh /usr/local/bin/cqlsh

# The client of the oracle kind: sqlplus of Oracle Instant Client, its Basic Light and SQL*Plus packages from Oracle's
# download site, and libaio1 of Debian, which it needs. The link on the PATH leads ksproxy to the folder of the program.
ARG TARGETARCH
RUN --mount=type=secret,id=build_ca set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends libaio1 unzip; \
    rm -rf /var/lib/apt/lists/*; \
    if [ -s /run/secrets/build_ca ]; then export CURL_CA_BUNDLE=/run/secrets/build_ca; fi; \
    case "$TARGETARCH" in amd64) arch=x64 ;; *) arch="$TARGETARCH" ;; esac; \
    for part in basiclite sqlplus; do \
      curl -fsSL -o /tmp/ic.zip "https://download.oracle.com/otn_software/linux/instantclient/2326200/instantclient-$part-linux.$arch-23.26.2.0.0.zip"; \
      unzip -q -o /tmp/ic.zip -d /opt/oracle; \
    done; \
    rm /tmp/ic.zip; \
    ln -s /opt/oracle/instantclient_23_26/sqlplus /usr/local/bin/sqlplus

# The clients of the kafka kind, in /opt/kafka/bin as in the examples, and the Java runtime of Debian that they run on.
# ksproxy passes them no JAVA_HOME, so java must be on the PATH, as Debian puts it. ~/secrets is the folder of the
# examples' client files; here it is /secrets, where the files of the run are mounted.
RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends openjdk-17-jre-headless; \
    rm -rf /var/lib/apt/lists/*; \
    ln -s /secrets /home/node/secrets
COPY --from=kafka /opt/kafka/bin /opt/kafka/bin
COPY --from=kafka /opt/kafka/libs /opt/kafka/libs
COPY --from=kafka /opt/kafka/config/tools-log4j2.yaml /opt/kafka/config/tools-log4j2.yaml

# kubectl, for the kubernetes examples: the program of k3s by that name, which needs no other file. ~/.kube is where the
# examples keep their kubeconfigs; the driver copies those of the run there from /kube.
COPY --from=k3s /bin/k3s /usr/local/bin/kubectl
RUN install -d -o node -g node -m 0700 /home/node/.kube

RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends sqlite3; \
    rm -rf /var/lib/apt/lists/*; \
    install -d -o node -g node -m 0755 /srv/shop /srv/notes

# The client of the mssql kind: Microsoft's Go sqlcmd, one program from its release on GitHub. The release has no
# checksum file; the sums are the sha256 digests that GitHub shows beside each file of the release v1.11.0. The build
# secret build_ca is used as for npx above.
RUN --mount=type=secret,id=build_ca \
    set -eux; \
    if [ -s /run/secrets/build_ca ]; then export CURL_CA_BUNDLE=/run/secrets/build_ca; fi; \
    case "$(dpkg --print-architecture)" in \
      amd64) arch=amd64 sum=2e41111d2e00782d50b9f8887bf603890af1e85e308708703e4ce27dc3c410e7 ;; \
      arm64) arch=arm64 sum=9e8540e7d8e6d9941a73846b7cf9bbbe20d20b2abb9b0f0fa43fdc35ea9f157f ;; \
      *) exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/sqlcmd.tar.bz2 "https://github.com/microsoft/go-sqlcmd/releases/download/v1.11.0/sqlcmd-linux-$arch.tar.bz2"; \
    echo "$sum  /tmp/sqlcmd.tar.bz2" | sha256sum -c -; \
    tar -xjf /tmp/sqlcmd.tar.bz2 -C /usr/local/bin sqlcmd; \
    rm /tmp/sqlcmd.tar.bz2

# A stand-in for the GitHub CLI, for the command examples (see the file).
COPY --chmod=0755 e2e/images/runner/gh /usr/local/bin/gh

# ksproxy from this checkout, as "From a checkout" in the README, and the e2e scripts. These change most, so they come
# last.
COPY package.json /opt/ksproxy/package.json
COPY bin /opt/ksproxy/bin
COPY src /opt/ksproxy/src
COPY e2e/setup /opt/ksproxy/e2e/setup
COPY e2e/driver /opt/ksproxy/e2e/driver
# The test of group m that runs against SQL Server, and what it imports.
COPY test/mssql-server.test.js test/temp.js test/guard.js /opt/ksproxy/test/
COPY test/fixtures/sql-tsql.js /opt/ksproxy/test/fixtures/sql-tsql.js
RUN chmod 0644 /home/node/.ssh/config && ln -s /opt/ksproxy/bin/ksproxy.js /usr/local/bin/ksproxy \
    && install -d -o node -g node -m 0755 /httplog
# The build context program: with a program file in it (E2E_PROGRAM of scripts/e2e.sh), that is ksproxy.
RUN --mount=type=bind,from=program,target=/mnt/program \
    if [ -f /mnt/program/ksproxy ]; then install -m 0755 /mnt/program/ksproxy /usr/local/bin/ksproxy; fi
USER node
WORKDIR /home/node
