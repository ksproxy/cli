#!/bin/bash
# Starts the ssh server for one login with the keys of this run, which the service make-secrets put in /secrets:
# host_key, authorized_keys, and on web1 also app_key and known_hosts, the key and the host key for the jump to app1,
# and wrong_key, a key that app1 does not accept (for the tunnel with a wrong jump key, e2e/driver/tunnels.js).
# E2E_PASSWORD_USER and E2E_JUMP_USER add logins for the saved ssh passwords (see below).
# $1 is the login: ops on web1, opsuser on app1; on web1 its authorized_keys also holds the second key of ops, limited
# to one forced command (see e2e/setup/secrets.sh). With E2E_FORWARDING=yes (app1 only) the server allows TCP forwarding,
# which the last server of a service tunnel needs; sshd keeps the first value it reads, so the setting goes in a file
# that comes before 10-e2e.conf, which says "AllowTcpForwarding no".
set -euo pipefail
login=$1
home=$(getent passwd "$login" | cut -d: -f6)

install -m 0600 /secrets/host_key /etc/ssh/ssh_host_ed25519_key
install -d -m 0700 -o "$login" -g "$login" "$home/.ssh"
install -m 0600 -o "$login" -g "$login" /secrets/authorized_keys "$home/.ssh/authorized_keys"
for file in app_key wrong_key known_hosts; do
  if [ -f "/secrets/$file" ]; then
    install -m 0600 -o "$login" -g "$login" "/secrets/$file" "$home/.ssh/$file"
  fi
done
users=$login
# E2E_FORWARD_USER (web1 only): a second login, with the key of /secrets/fwd_authorized_keys, whose line limits it as
# docs/TUNNELS.md says ("Keys limited on the servers"), and which alone may forward TCP on this server. The Match block
# goes at the end of the main file, after every setting for all users.
if [ -n "${E2E_FORWARD_USER:-}" ]; then
  fwd=$E2E_FORWARD_USER
  useradd --create-home --shell /bin/bash "$fwd"
  usermod --password '*' "$fwd"
  fwd_home=$(getent passwd "$fwd" | cut -d: -f6)
  install -d -m 0700 -o "$fwd" -g "$fwd" "$fwd_home/.ssh"
  install -m 0600 -o "$fwd" -g "$fwd" /secrets/fwd_authorized_keys "$fwd_home/.ssh/authorized_keys"
  printf '\nMatch User %s\n  AllowTcpForwarding yes\n' "$fwd" >> /etc/ssh/sshd_config
  users="$users $fwd"
fi
# E2E_PASSWORD_USER: a login with a password and no key, the saved ssh password of docs/kinds/ssh.md. The password is the
# file /secrets/password, and only this login may use one (the Match block, at the end of the main file as above). Only
# the password method is on, so a wrong value ends the login with one failure.
if [ -n "${E2E_PASSWORD_USER:-}" ]; then
  pw=$E2E_PASSWORD_USER
  useradd --create-home --shell /bin/bash "$pw"
  printf '%s:%s\n' "$pw" "$(cat /secrets/password)" | chpasswd
  printf '\nMatch User %s\n  PasswordAuthentication yes\n  AuthenticationMethods password\n' "$pw" >> /etc/ssh/sshd_config
  users="$users $pw"
fi
# E2E_JUMP_USER (web1 only): a login with the key of the runner (/secrets/jump_authorized_keys) that may forward a stream
# to app1:22 and nothing else, so that a ProxyJump through web1 reaches app1 while "ops" still may not forward.
if [ -n "${E2E_JUMP_USER:-}" ]; then
  jump=$E2E_JUMP_USER
  useradd --create-home --shell /bin/bash "$jump"
  usermod --password '*' "$jump"
  jump_home=$(getent passwd "$jump" | cut -d: -f6)
  install -d -m 0700 -o "$jump" -g "$jump" "$jump_home/.ssh"
  install -m 0600 -o "$jump" -g "$jump" /secrets/jump_authorized_keys "$jump_home/.ssh/authorized_keys"
  printf '\nMatch User %s\n  AllowTcpForwarding yes\n  PermitOpen app1:22\n  PermitTTY no\n  ForceCommand /bin/false\n' "$jump" >> /etc/ssh/sshd_config
  users="$users $jump"
fi
printf 'AllowUsers %s\n' "$users" > /etc/ssh/sshd_config.d/20-login.conf
if [ "${E2E_FORWARDING:-no}" = yes ]; then
  printf 'AllowTcpForwarding yes\n' > /etc/ssh/sshd_config.d/05-forwarding.conf
fi
# E2E_SQLITE_FILE (app1 only): the database file of the sqlite target sq-tunnel (e2e/driver/sqlite.js), made at each
# start in a folder of root, then given to the login and made read-only for it. Orders 1 to 40: order N belongs to
# customer (N - 1) mod 5 + 1, is paid when N is even and else shipped, and has the total N * 3.5 as text with two
# decimals. With auto_vacuum incremental, the pages of the table pad stay free in the file, so that
# pragma incremental_vacuum would give them back if it could write. The driver computes the same values.
if [ -n "${E2E_SQLITE_FILE:-}" ]; then
  install -d -m 0755 "$(dirname "$E2E_SQLITE_FILE")"
  sqlite3 -init /dev/null -batch -bail "$E2E_SQLITE_FILE" <<'SQL'
pragma auto_vacuum = incremental;
create table orders (id integer primary key, customer_id integer not null, status text not null, total text not null);
insert into orders (id, customer_id, status, total)
  with recursive n(i) as (select 1 union all select i + 1 from n where i < 40)
  select i, (i - 1) % 5 + 1, case i % 2 when 0 then 'paid' else 'shipped' end, printf('%.2f', i * 3.5) from n;
create table pad (b blob);
insert into pad values (zeroblob(65536));
drop table pad;
SQL
  chown "$login:$login" "$E2E_SQLITE_FILE"
  chmod 0400 "$E2E_SQLITE_FILE"
fi

exec /usr/sbin/sshd -D -e
