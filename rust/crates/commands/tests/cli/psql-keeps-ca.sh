#!/bin/sh
# Stands for a psql that keeps the CA file it is given, as <state>/bundle.seen, and then finds the certificate bad.
[ "$1" = --version ] && { echo 'psql (PostgreSQL) 16.4'; exit 0; }
cp "$PGSSLROOTCERT" "$(dirname "$PGSSLROOTCERT")/../bundle.seen"
echo 'psql: error: connection to server failed: SSL error: certificate verify failed' >&2
exit 2
