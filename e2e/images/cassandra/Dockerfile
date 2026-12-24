# Cassandra 5.0 with password login, the Cassandra authorizer and TLS on the native port beside plain connections
# (docs/kinds/cassandra.md), with the events keyspace and the two roles of the e2e tests, which start.sh makes.
FROM cassandra:5.0

RUN set -eux; \
    conf=/etc/cassandra/cassandra.yaml; \
    sed -i -e 's/^authenticator: .*/authenticator: PasswordAuthenticator/' -e 's/^authorizer: .*/authorizer: CassandraAuthorizer/' "$conf"; \
    sed -i -e '/^client_encryption_options:/,/^  require_client_auth:/c\client_encryption_options:\n  enabled: true\n  optional: true\n  ssl_context_factory:\n    class_name: org.apache.cassandra.security.PEMBasedSslContextFactory\n  keystore: /tmp/server.pem\n  require_client_auth: false' "$conf"

COPY --chmod=0755 start.sh /usr/local/bin/e2e-start
ENTRYPOINT ["e2e-start"]
