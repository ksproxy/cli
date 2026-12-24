# Oracle Database Free for the e2e tests: the orders and tickets of the examples of docs/kinds/oracle.md with their two
# logins, and a listener that speaks plain TCP on 1521 and TLS on 2484 with the certificate of the run for the name
# oracle. The download here is the image gvenzl/oracle-free:slim.
FROM gvenzl/oracle-free:slim

COPY --chmod=0644 seed.sh /container-entrypoint-initdb.d/10-seed.sh
