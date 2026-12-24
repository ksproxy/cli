# The seed of the oracle server, which the image sources once, as the user oracle, when the database is first opened. The
# passwords of the two logins, the certificate (in ewallet.p12) and its password are made per run by the service
# make-secrets. Orders 1 to 20: order N has the status open, or closed when N is a multiple of 3. Tickets 1 to 30 have
# no assignee. The driver computes the same values.
#
# The listener gets a TCPS address with a wallet that the database itself makes from ewallet.p12 (the image has no
# program that makes one). The mark /tmp/e2e-ready tells the health check that all of it is done.

mkdir -p /tmp/wallet
cp /secrets/ewallet.p12 /tmp/wallet/ewallet.p12

sqlplus -S / as sysdba <<SQL
whenever sqlerror exit failure
administer key management create auto_login keystore from keystore '/tmp/wallet' identified by "$(cat /secrets/wallet_password)";
alter session set container = FREEPDB1;
create user shop no authentication quota unlimited on users;
create table shop.orders (order_id number primary key, status varchar2(16) not null);
insert into shop.orders select level, case when mod(level, 3) = 0 then 'closed' else 'open' end from dual connect by level <= 20;
create table shop.tickets (id number primary key, assignee varchar2(64));
insert into shop.tickets (id) select level from dual connect by level <= 30;
create public synonym orders for shop.orders;
create public synonym tickets for shop.tickets;
create user agent_ro identified by "$(cat /secrets/agent_ro_password)";
create user agent_rw identified by "$(cat /secrets/agent_rw_password)";
grant create session to agent_ro, agent_rw;
grant select on shop.orders to agent_ro;
grant select, update (assignee) on shop.tickets to agent_rw;
commit;
exit
SQL

cat > "$ORACLE_HOME/network/admin/listener.ora" <<'ORA'
LISTENER =
  (DESCRIPTION_LIST =
    (DESCRIPTION =
      (ADDRESS = (PROTOCOL = IPC)(KEY = EXTPROC_FOR_FREE))
      (ADDRESS = (PROTOCOL = TCP)(HOST=)(PORT = 1521))
      (ADDRESS = (PROTOCOL = TCPS)(HOST=)(PORT = 2484))
    )
  )
DEFAULT_SERVICE_LISTENER = FREE
WALLET_LOCATION = (SOURCE = (METHOD = FILE)(METHOD_DATA = (DIRECTORY = /tmp/wallet)))
SSL_CLIENT_AUTHENTICATION = FALSE
ORA
printf '%s\n' 'WALLET_LOCATION = (SOURCE = (METHOD = FILE)(METHOD_DATA = (DIRECTORY = /tmp/wallet)))' \
  'SSL_CLIENT_AUTHENTICATION = FALSE' >> "$ORACLE_HOME/network/admin/sqlnet.ora"
lsnrctl stop > /dev/null
lsnrctl start > /dev/null
printf '%s\n' 'alter system register;' exit | sqlplus -S / as sysdba
touch /tmp/e2e-ready
