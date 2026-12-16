// Point 1: the logins, with each method, with and without TLS, with an empty and a filled cache of caching_sha2_password,
// a wrong password, users that do not exist, an expired password, a password outside ASCII and an empty one.
import path from 'node:path';
import {
  CERTS, docker, helper, PW, report, request, rootSql, SERVERS, WRONG,
} from './lib.mjs';

const CA1 = path.join(CERTS, 'ca1.pem');
const rows = [];
async function one(label, server, fields) {
  const r = await helper(request(server, fields));
  rows.push({
    label, server, exit: r.exitCode, out: r.stdout.trim().slice(0, 200), err: r.stderr.trim().slice(0, 400),
  });
}

for (const [srv, notls, family] of [['tr-my', 'tr-my-notls', 'mysql'], ['tr-ma', 'tr-ma-notls', 'mariadb']]) {
  // caching_sha2_password over TLS: an empty cache, then a filled one, in each mode.
  for (const s of [srv, notls]) await rootSql(s, 'FLUSH PRIVILEGES');
  await one('sha2, empty cache, TLS prefer', srv, { user: 'sha2_user', statement: 'select current_user()' });
  await one('sha2, filled cache, TLS prefer', srv, { user: 'sha2_user', statement: 'select current_user()' });
  await one('sha2, filled cache, TLS verify', srv, { user: 'sha2_user', tls: 'verify', caFile: CA1, statement: 'select current_user()' });
  await rootSql(srv, 'FLUSH PRIVILEGES');
  await one('sha2, empty cache, TLS verify', srv, { user: 'sha2_user', tls: 'verify', caFile: CA1, statement: 'select current_user()' });
  await rootSql(srv, 'FLUSH PRIVILEGES');
  await one('sha2, empty cache, TLS require', srv, { user: 'sha2_user', tls: 'require', statement: 'select current_user()' });
  // Without TLS the long form is refused, with the text that names the way out and the other causes.
  await one('sha2, empty cache, server without TLS', notls, { user: 'sha2_user', statement: 'select current_user()' });
  // The program logs in once without TLS with the RSA key of the server, which fills the cache of a MySQL server.
  const fill = family === 'mysql'
    ? ['mysql', '--no-defaults', '--ssl-mode=DISABLED', '--get-server-public-key']
    : ['mariadb', '--no-defaults', '--skip-ssl'];
  const once = await docker(['exec', '-e', 'MYSQL_PWD', `tr-cli-${family}`, ...fill, `-h${SERVERS[notls]}`, '-usha2_user', 'trial', '-e', 'select 1'], {
    env: { MYSQL_PWD: PW.sha2_user },
  });
  rows.push({ label: `the program ${family} logs in once without TLS`, server: notls, exit: once.code, err: once.stderr.trim() });
  await one('sha2, after that login, server without TLS', notls, { user: 'sha2_user', statement: 'select current_user()' });
  await one('the TLS check (statement null), after that login, server without TLS', notls, { user: 'sha2_user', statement: null });
  // mysql_native_password.
  await one('native, TLS prefer', srv, { user: 'native_user', statement: 'select current_user()' });
  await one('native, server without TLS', notls, { user: 'native_user', statement: 'select current_user()' });
  // A wrong password, and users that do not exist: a MySQL server picks a method by the name of the user.
  await one('native, wrong password', srv, { user: 'native_user', password: WRONG });
  await one('sha2, wrong password, TLS', srv, { user: 'sha2_user', password: WRONG });
  await one('sha2, wrong password, server without TLS', notls, { user: 'sha2_user', password: WRONG });
  for (const user of ['nobody_here', 'ghost_a', 'ghost_b', 'ghost_c', 'ghost_d', 'ghost_e', 'ghost_f']) {
    await one(`user ${user} that does not exist, TLS`, srv, { user, password: WRONG });
    await one(`user ${user} that does not exist, server without TLS`, notls, { user, password: WRONG });
  }
  // Methods the client does not speak.
  if (family === 'mysql') await one('sha256_password user', srv, { user: 'sha256_user' });
  if (family === 'mariadb') await one('ed25519 user', srv, { user: 'ed_user' });
  // An expired password.
  await one('expired password', srv, { user: 'expired_user' });
  // A password outside ASCII, and an empty one.
  await one('password outside ASCII, TLS', srv, { user: 'uni_user', statement: 'select current_user()' });
  await one('password outside ASCII, server without TLS', notls, { user: 'uni_user', statement: 'select current_user()' });
  await one('empty password, TLS', srv, { user: 'empty_user', statement: 'select current_user()' });
  await one('empty password, server without TLS', notls, { user: 'empty_user', statement: 'select current_user()' });
  // A database that does not exist.
  await one('database that does not exist', srv, { user: 'native_user', database: 'no_such_db' });
}

report(rows);
