import test from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_STRING_BYTES, MYSQL_STRINGS, POSTGRES_STRINGS, REDIS_STRINGS, STRING_TEXTS, channelBinding, describe, hiddenParts,
  isTlsOption, laterForm, optionKey, optionRefused, otherScheme, readConnectionString, tlsAsked, unusedNote, unusedOptions,
} from '../src/kinds/engines/connection-string.js';
import { checkDbHost, checkDbName } from '../src/kinds/engines/sql-service.js';
import { checkHostName } from '../src/kinds/redis/index.js';
import { checkInteger } from '../src/inventory/checks.js';
import { batchForms } from '../src/kinds/mysql/index.js';
import { escapeText } from '../src/kinds/engines/resp.js';
import { passwordParts, uriPieces } from '../src/kinds/mongodb/document.js';

// The reader of connection strings (src/kinds/engines/connection-string.js), alone: the forms of section 6 of the plan,
// each refusal of section 2 with the search for every piece of the string in its text, hiddenParts with broken strings,
// and tlsAsked with the whole table of section 3. Made-up values only.

// The checks of the written fields, as the kinds will pass them.
const SQL_CHECKS = {
  host: (value) => checkDbHost(value, ''),
  port: (value) => checkInteger(value, null, 1, 65535, 'port'),
  user: (value) => checkDbName(value, 'user'),
  database: (value) => checkDbName(value, 'database'),
};
const REDIS_CHECKS = {
  host: (value) => checkHostName(value, ''),
  database: (value) => {
    if (!/^\d{1,5}$/.test(value)) throw new Error('db: must be an integer from 0 to 65535');
    checkInteger(Number(value), 0, 0, 65535, 'db');
  },
};
const PG = { ...POSTGRES_STRINGS, check: SQL_CHECKS };
const MY = { ...MYSQL_STRINGS, check: SQL_CHECKS };
const RD = { ...REDIS_STRINGS, check: REDIS_CHECKS };

const NAME = 'SHOP_DB_URI';
const CANNOT_READ = `${NAME} cannot be read as a connection string; write @ : / ? # % & and + in a user name or password as %40 %3A %2F %3F %23 %25 %26 %2B`;
const LATER = `${NAME} holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "credentials.user" and "credentials.password"`;
const PG_SCHEME = `${NAME} does not hold a connection string that starts with postgres:// or postgresql:// (each as "scheme://")`;
const MY_SCHEME = `${NAME} does not hold a connection string that starts with mysql://, mariadb:// or mysql2:// (each as "scheme://")`;
const RD_SCHEME = `${NAME} does not hold a connection string that starts with redis:// or rediss:// (each as "scheme://")`;
const SEVERAL = `${NAME} names several servers; ksproxy connects to one`;
const NO_SERVER = `${NAME} names no server that ksproxy can use`;
const TWICE = `${NAME} gives a login in two places`;
const USER_TEXT = `${NAME}: user: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"`;
const DATABASE_TEXT = `${NAME}: database: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"`;
const HOST_TEXT = `${NAME}: host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"`;
const option = (name) => `${NAME} sets the option "${name}", which ksproxy does not take from a string`;

const result = (text, kind) => readConnectionString(text, kind);
const told = (text, kind) => describe(NAME, result(text, kind));

const BASE = {
  scheme: 'postgres', driver: '', jdbc: false, host: 'db.example.test', ipv6: false, port: null, user: 'shop', password: 'Zq7-made-up', database: 'shop', options: [],
};

// Strings that are read, with what differs from BASE.
const READ = [
  ['postgres://shop:Zq7-made-up@db.example.test:5432/shop', PG, { port: 5432 }],
  ['postgres://shop:Zq7-made-up@db.example.test/shop', PG, {}],
  ['postgresql://shop:Zq7-made-up@db.example.test/shop', PG, { scheme: 'postgresql' }],
  ['POSTGRESQL://shop:Zq7-made-up@db.example.test/shop', PG, { scheme: 'postgresql' }],
  ['postgresql+psycopg2://shop:Zq7-made-up@db.example.test/shop', PG, { scheme: 'postgresql', driver: 'psycopg2' }],
  ['postgresql+asyncpg://shop:Zq7-made-up@db.example.test/shop', PG, { scheme: 'postgresql', driver: 'asyncpg' }],
  ['jdbc:postgresql://db.example.test:5432/shop?user=shop&password=Zq7-made-up', PG, { scheme: 'postgresql', jdbc: true, port: 5432 }],
  ['JDBC:postgresql://db.example.test/shop?user=shop&password=Zq7-made-up', PG, { scheme: 'postgresql', jdbc: true }],
  ['Jdbc:PostgreSQL://db.example.test/shop?password=Zq7-made-up&user=shop', PG, { scheme: 'postgresql', jdbc: true }],
  ['jdbc:postgresql://db.example.test/shop', PG, {
    scheme: 'postgresql', jdbc: true, user: '', password: '',
  }],
  ['jdbc:postgresql://db.example.test/shop?user=shop', PG, { scheme: 'postgresql', jdbc: true, password: '' }],
  ['jdbc:postgresql://db.example.test/shop?user=shop&password=Zq7%2Bmade', PG, { scheme: 'postgresql', jdbc: true, password: 'Zq7+made' }],
  ['postgres://postgres.abcdef:Zq7-made-up@pooler.example.test:6543/postgres', PG, {
    user: 'postgres.abcdef', host: 'pooler.example.test', port: 6543, database: 'postgres',
  }],
  ['postgres://shop@db.example.test/shop', PG, { password: '' }],
  ['postgres://shop:@db.example.test/shop', PG, { password: '' }],
  ['postgres://db.example.test/shop', PG, { user: '', password: '' }],
  ['postgres://shop:Zq7-made-up@db.example.test', PG, { database: '' }],
  ['postgres://shop:Zq7-made-up@db.example.test/', PG, { database: '' }],
  ['postgres://shop:Zq7-made-up@192.0.2.10:5432/shop', PG, { host: '192.0.2.10', port: 5432 }],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?', PG, {}],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?&&', PG, {}],
  ['postgres://shop:Zq7-made-up@db.example.test?sslmode=require', PG, {
    database: '', options: [{ name: 'sslmode', key: 'sslmode', value: 'require' }],
  }],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?sslmode=require&channel_binding=require&application_name=a%20b+c', PG, {
    options: [
      { name: 'sslmode', key: 'sslmode', value: 'require' },
      { name: 'channel_binding', key: 'channelbinding', value: 'require' },
      { name: 'application_name', key: 'applicationname', value: 'a b+c' },
    ],
  }],
  ['postgres://shop:endpoint=ep-cool-1;Zq7-made-up@ep-cool-1.example.test/shop?sslmode=require', PG, {
    host: 'ep-cool-1.example.test', password: 'endpoint=ep-cool-1;Zq7-made-up', options: [{ name: 'sslmode', key: 'sslmode', value: 'require' }],
  }],
  ['postgres://shop:a:b+c@db.example.test/shop', PG, { password: 'a:b+c' }],
  ['postgres://shop:p%40%3A%2F%3F%23%25%2B%20%C3%A9x@db.example.test/shop', PG, { password: 'p@:/?#%+ \u00e9x' }],
  ['postgres://shop:p%3a%2f%3f@db.example.test/shop', PG, { password: 'p:/?' }],
  ['postgres://sh%6Fp:Zq7-made-up@db.example.test/sh%6fp', PG, {}],
  ['mysql://shop:Zq7-made-up@db.example.test:3306/shop', MY, { scheme: 'mysql', port: 3306 }],
  ['mariadb://shop:Zq7-made-up@db.example.test/shop', MY, { scheme: 'mariadb' }],
  ['mysql2://shop:Zq7-made-up@db.example.test/shop', MY, { scheme: 'mysql2' }],
  ['mysql+pymysql://shop:Zq7-made-up@db.example.test/shop', MY, { scheme: 'mysql', driver: 'pymysql' }],
  ['MySQL+AioMySQL://shop:Zq7-made-up@db.example.test/shop', MY, { scheme: 'mysql', driver: 'aiomysql' }],
  ['jdbc:mysql://db.example.test:3306/shop?user=shop&password=Zq7-made-up', MY, { scheme: 'mysql', jdbc: true, port: 3306 }],
  ['jdbc:mariadb://db.example.test/shop?user=shop&password=Zq7-made-up', MY, { scheme: 'mariadb', jdbc: true }],
  ['redis://default:Zq7-made-up@cache.example.test:6379/0', RD, {
    scheme: 'redis', host: 'cache.example.test', port: 6379, user: 'default', database: '0',
  }],
  ['rediss://:Zq7-made-up@cache.example.test:6380', RD, {
    scheme: 'rediss', host: 'cache.example.test', port: 6380, user: '', database: '',
  }],
  ['redis://cache.example.test', RD, {
    scheme: 'redis', host: 'cache.example.test', user: '', password: '', database: '',
  }],
  ['redis://[2001:db8::1]:6379/2', RD, {
    scheme: 'redis', host: '2001:db8::1', ipv6: true, port: 6379, user: '', password: '', database: '2',
  }],
  ['redis://[2001:DB8::1]', RD, {
    scheme: 'redis', host: '2001:DB8::1', ipv6: true, user: '', password: '', database: '',
  }],
  // A port with leading zeros is its number; a host with a dot at its end is kept, as a written host is.
  ['postgres://shop:Zq7-made-up@db.example.test:05432/shop', PG, { port: 5432 }],
  ['postgres://shop:Zq7-made-up@db.example.test./shop', PG, { host: 'db.example.test.' }],
];

test('readConnectionString reads each form of section 6', () => {
  for (const [text, kind, differs] of READ) {
    assert.deepEqual(result(text, kind), { ...BASE, ...differs }, text);
  }
});

test('a password with each special character, raw where a URL allows it and encoded, is read as it is', () => {
  for (const char of "!$&'()*+,;=:~[] ") {
    assert.equal(result(`postgres://shop:a${char}b@db.example.test/shop`, PG).password, `a${char}b`, char);
  }
  for (const char of "!$&'()*+,;=:~[] @/?#%\"<>\\^`{|}") {
    const code = `%${char.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0')}`;
    assert.equal(result(`postgres://shop:a${code}b@db.example.test/shop`, PG).password, `a${char}b`, code);
    assert.equal(result(`postgres://shop:a${code.toLowerCase()}b@db.example.test/shop`, PG).password, `a${char}b`, code);
  }
});

test('a string of 8 KiB is read, one of a byte more cannot be read', () => {
  const start = 'postgres://shop:';
  const end = '@db.example.test/shop';
  const exact = `${start}${'a'.repeat(MAX_STRING_BYTES - start.length - end.length)}${end}`;
  assert.equal(Buffer.byteLength(exact), 8192);
  assert.equal(result(exact, PG).host, 'db.example.test');
  assert.equal(told(`${start}${'a'.repeat(MAX_STRING_BYTES - start.length - end.length - 1)}\u00e9${end}`, PG), CANNOT_READ);
  assert.equal(told(`${start}a${exact.slice(start.length)}`, PG), CANNOT_READ);
});

// Strings that are refused, with the whole text after the name of the variable.
const REFUSED = [
  // Step 1: the raw text.
  ['', PG, CANNOT_READ],
  [' postgres://shop:Zq7-made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop ', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop\n', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop\r\n', PG, CANNOT_READ],
  ['postgres://shop:Zq7\tmade-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7\nmade-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7\u0085made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7\u2028made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7\ud800made-up@db.example.test/shop', PG, CANNOT_READ],
  // Step 2 and 3: the scheme.
  ['mongodb://shop:Zq7-made-up@db.example.test/shop', PG, PG_SCHEME],
  ['mysql://shop:Zq7-made-up@db.example.test/shop', PG, PG_SCHEME],
  ['postgres:/shop/Zq7-made-up/db.example.test', PG, PG_SCHEME],
  ['db.example.test', PG, PG_SCHEME],
  ['postgresql+unknown://shop:Zq7-made-up@db.example.test/shop', PG, PG_SCHEME],
  ['postgresql+psycopg2+asyncpg://shop:Zq7-made-up@db.example.test/shop', PG, PG_SCHEME],
  ['jdbc:postgresql+psycopg2://shop:Zq7-made-up@db.example.test/shop', PG, PG_SCHEME],
  ['jdbc:jdbc:postgresql://db.example.test/shop', PG, PG_SCHEME],
  ['jdbc:postgresql:shop', PG, PG_SCHEME],
  ['mysql+srv://shop:Zq7-made-up@db.example.test/shop', MY, MY_SCHEME],
  ['postgres://shop:Zq7-made-up@db.example.test/shop', MY, MY_SCHEME],
  ['redis+sentinel://Zq7-made-up@cache.example.test/0', RD, RD_SCHEME],
  ['jdbc:redis://cache.example.test/0', RD, RD_SCHEME],
  ['unix://Zq7-made-up@/run/redis.sock', RD, RD_SCHEME],
  // Left for later.
  ['host=db.example.test port=5432 dbname=shop user=shop password=Zq7-made-up', PG, LATER],
  ['Server=db.example.test;User ID=shop;Password=Zq7-made-up', MY, LATER],
  ['Host=db.example.test;Username=shop;Password=Zq7-made-up', PG, LATER],
  ['shop:Zq7-made-up@tcp(db.example.test:3306)/shop', MY, LATER],
  ['shop:Zq7-made-up@unix(/run/mysqld.sock)/shop', MY, LATER],
  ['cache.example.test:6380,password=Zq7-made-up,ssl=True', RD, LATER],
  ['{"host":"db.example.test","port":5432,"username":"shop","password":"Zq7-made-up","dbname":"shop"}', PG, LATER],
  ['{\n  "host": "db.example.test",\n  "password": "Zq7-made-up"\n}', PG, LATER],
  // Step 4: a raw @ after the login, a second @, a fragment.
  ['redis://default:1234?cd@cache.example.test:6379/0', RD, CANNOT_READ],
  ['postgres://shop:1234/cd@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7@made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?application_name=x@y', PG, CANNOT_READ],
  ['postgres://shop:Zq7#made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop#frag', PG, CANNOT_READ],
  // Step 5: several servers.
  ['postgres://shop:Zq7-made-up@db1.example.test,db2.example.test/shop', PG, SEVERAL],
  ['postgres://shop:Zq7-made-up@db1.example.test:5432,db2.example.test:5433/shop', PG, SEVERAL],
  // Step 6: the server.
  ['postgres:///shop', PG, NO_SERVER],
  ['postgres://shop:Zq7-made-up@/shop', PG, NO_SERVER],
  ['postgres://shop:Zq7-made-up@:5432/shop', PG, NO_SERVER],
  ['postgres://%2Frun%2Fpostgresql/shop', PG, NO_SERVER],
  ['redis://Zq7-made-up@[fe80::1%25eth0]:6379', RD, NO_SERVER],
  ['postgres://shop:Zq7-made-up@db.example.test:0/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:65536/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:543210/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:pgport/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example!test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db example.test/shop', PG, CANNOT_READ],
  ['redis://[2001:db8::zz]:6379', RD, CANNOT_READ],
  ['redis://[192.0.2.10]:6379', RD, CANNOT_READ],
  ['redis://[2001:db8::1:6379', RD, CANNOT_READ],
  ['redis://2001:db8::1/0', RD, CANNOT_READ],
  // Step 7: options.
  ['postgres://shop:Zq7-made-up@db.example.test/shop?ssl', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?=require', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?1ssl=require', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?ssl%6dode=require', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?h%6Fst=other.example.test', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:+1/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test:0x10/shop', PG, CANNOT_READ],
  ['jdbc:postgresql://db.example.test/shop?user=shop&pass%77ord=Zq7-made-up', PG, CANNOT_READ],
  ['jdbc:postgresql://db.example.test/shop?user=shop&amp;sslmode=disable', PG, CANNOT_READ],
  ['jdbc:postgresql://db.example.test/shop?user=shop&password=Zq7+made-up', PG, CANNOT_READ],
  ['jdbc:postgresql://db.example.test/shop?user=sh+op&password=Zq7-made-up', PG, CANNOT_READ],
  // Step 8: escapes.
  ['postgres://shop:Zq7%made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7%G1made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7%4@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7%E9made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7%0Amade-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://sh%00op:Zq7-made-up@db.example.test/shop', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/sh%09op', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?application_name=x%0Dy', PG, CANNOT_READ],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?application_name=x%y', PG, CANNOT_READ],
  // Options that would change the server, the login or the database.
  ['postgres://shop:Zq7-made-up@db.example.test/shop?host=other.example.test', PG, option('host')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?hostaddr=192.0.2.20', PG, option('hostaddr')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?port=5433', PG, option('port')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?user=other', PG, option('user')],
  ['postgres://shop@db.example.test/shop?password=Zq7-made-up', PG, option('password')],
  ['postgres://shop@db.example.test/shop?Pass_Word=Zq7-made-up', PG, option('password')],
  ['mysql://shop:Zq7-made-up@db.example.test/shop?username=other', MY, option('username')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?dbname=other', PG, option('dbname')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?database=other', PG, option('database')],
  ['jdbc:mysql://db.example.test/shop?databaseName=other', MY, option('databaseName')],
  ['redis://cache.example.test/0?db=3', RD, option('db')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?service=other', PG, option('service')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?passfile=/tmp/x', PG, option('passfile')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?options=-csearch_path%3Dx', PG, option('options')],
  ['mysql://shop:Zq7-made-up@db.example.test/shop?socket=/tmp/x.sock', MY, option('socket')],
  ['mysql://shop:Zq7-made-up@db.example.test/shop?unix_socket=/tmp/x.sock', MY, option('unixSocket')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?PGHOST=other.example.test', PG, option('pghost')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?pgport=5433', PG, option('pgport')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?pgdbname=other', PG, option('pgdbname')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?servicefile=/tmp/x', PG, option('servicefile')],
  ['mysql://shop:Zq7-made-up@db.example.test/shop?localSocket=/tmp/x', MY, option('localSocket')],
  ['mysql://shop:Zq7-made-up@db.example.test/shop?pipe=x', MY, option('pipe')],
  ['jdbc:mariadb://db.example.test/shop?namedPipe=x', MY, option('namedPipe')],
  ['jdbc:mysql://db.example.test/shop?protocol=pipe', MY, option('protocol')],
  ['postgres://shop:Zq7-made-up@db.example.test/shop?sslhostname=other.example.test', PG, option('sslhostname')],
  ['jdbc:postgresql://db.example.test/shop?User=shop', PG, option('user')],
  ['jdbc:postgresql://db.example.test/shop?user=shop&PASSWORD=Zq7-made-up', PG, option('password')],
  // A login in two places.
  ['jdbc:postgresql://shop:Zq7-made-up@db.example.test/shop?user=shop', PG, TWICE],
  ['jdbc:mysql://shop@db.example.test/shop?password=Zq7-made-up', MY, TWICE],
  ['jdbc:postgresql://db.example.test/shop?user=shop&user=other', PG, TWICE],
  ['jdbc:postgresql://db.example.test/shop?password=Zq7-made-up&password=other', PG, TWICE],
  // Step 9: each part passes the check of its written field, with that field's text.
  ['postgres://sh%20op:Zq7-made-up@db.example.test/shop', PG, USER_TEXT],
  ['postgres://-shop:Zq7-made-up@db.example.test/shop', PG, USER_TEXT],
  ['postgres://shop%40server:Zq7-made-up@db.example.test/shop', PG, USER_TEXT],
  ['jdbc:postgresql://db.example.test/shop?user=sh%20op', PG, USER_TEXT],
  ['postgres://shop:Zq7-made-up@db.example.test/x%20host%3Devil', PG, DATABASE_TEXT],
  ['postgres://shop:Zq7-made-up@db.example.test/shop/other', PG, DATABASE_TEXT],
  ['postgres://shop:Zq7-made-up@db.example.test/shop%2Fother', PG, DATABASE_TEXT],
  ['postgres://shop:Zq7-made-up@[2001:db8::1]:5432/shop', PG, HOST_TEXT],
  ['postgres://shop:Zq7-made-up@-db.example.test/shop', PG, HOST_TEXT],
  ['mysql://shop:Zq7-made-up@db.example.test/shop/other', MY, DATABASE_TEXT],
  ['redis://cache_1.example.test:6379/0', RD, `${NAME}: host: must be a host name or an IP address`],
  ['redis://cache.example.test/1e2', RD, `${NAME}: db: must be an integer from 0 to 65535`],
  ['redis://cache.example.test/123456', RD, `${NAME}: db: must be an integer from 0 to 65535`],
  ['redis://cache.example.test/99999', RD, `${NAME}: db: must be an integer from 0 to 65535`],
  ['redis://cache.example.test/0/1', RD, `${NAME}: db: must be an integer from 0 to 65535`],
];

test('readConnectionString refuses each string of section 2 with its text', () => {
  for (const [text, kind, expected] of REFUSED) {
    assert.equal(told(text, kind), expected, JSON.stringify(text));
  }
  assert.equal(told(undefined, PG), CANNOT_READ);
  assert.equal(told(42, PG), CANNOT_READ);
});

// Words that a text may hold because they are its own: the schemes, jdbc, and option names of the fixed list.
const OWN_WORDS = new Set([
  ...POSTGRES_STRINGS.schemes, ...MYSQL_STRINGS.schemes, ...REDIS_STRINGS.schemes, 'jdbc', 'host', 'hostaddr', 'port', 'user', 'username',
  'password', 'dbname', 'database', 'databasename', 'service', 'passfile', 'options', 'socket', 'unix_socket',
  'pghost', 'pgport', 'pgdbname', 'servicefile', 'localsocket', 'pipe', 'namedpipe', 'protocol', 'sslhostname',
]);

test('no text of a refusal holds a piece of the string', () => {
  const strings = [...REFUSED, ...READ.map(([text]) => [`${text}#x`, PG])];
  for (const [text, kind] of strings) {
    const { error } = result(text, kind);
    assert.equal(typeof error, 'string', text);
    const pieces = text.split(/[@:/?#%+&=;,\s[\]{}()"]/).filter((piece) => piece.length >= 3 && !OWN_WORDS.has(piece.toLowerCase()));
    // A piece is looked for as a word of its own, in any letter case: "pass" of pass%77ord is not "password".
    const words = new Set(error.toLowerCase().split(/[^a-z0-9_.-]+/));
    for (const piece of pieces) assert.ok(!words.has(piece.toLowerCase()), `${JSON.stringify(text)}: ${piece} is in ${error}`);
    for (const piece of pieces.filter((one) => one.length >= 6)) assert.ok(!error.includes(piece), `${JSON.stringify(text)}: ${piece} is in ${error}`);
  }
});

test('a password that starts with digits never becomes a port, and the host is never a piece of the login', () => {
  for (const [text, kind] of [
    ['redis://default:1234?cd@cache.example.test:6379/0', RD],
    ['postgres://shop:1234/cd@db.example.test/shop', PG],
    ['redis://default:1234#cd@cache.example.test:6379/0', RD],
  ]) {
    const read = result(text, kind);
    assert.equal(read.host, undefined);
    assert.equal(read.error, STRING_TEXTS.cannotRead);
  }
});

test('the reader runs each check it is given on each part the string holds, and none on a part it lacks', () => {
  const seen = [];
  const check = Object.fromEntries(['host', 'port', 'user', 'database'].map((part) => [part, (value) => seen.push([part, value])]));
  result('postgres://shop:Zq7-made-up@db.example.test:5432/shop', { ...POSTGRES_STRINGS, check });
  assert.deepEqual(seen, [['host', 'db.example.test'], ['port', 5432], ['user', 'shop'], ['database', 'shop']]);
  seen.length = 0;
  result('postgres://db.example.test', { ...POSTGRES_STRINGS, check });
  assert.deepEqual(seen, [['host', 'db.example.test']]);
  const low = { port: (value) => checkInteger(value, null, 1024, 65535, 'port') };
  assert.equal(told('postgres://db.example.test:80/shop', { ...POSTGRES_STRINGS, check: low }), `${NAME}: port: must be an integer from 1024 to 65535`);
  // Without checks and without drivers or jdbc the reader takes what its own rules let through.
  assert.equal(result('postgres://-shop@db.example.test/a/b', { schemes: ['postgres'] }).database, 'a/b');
  assert.equal(told('postgres+psycopg://db.example.test/a', { schemes: ['postgres'] }), `${NAME} does not hold a connection string that starts with postgres:// (each as "scheme://")`);
  assert.equal(told('jdbc:postgres://db.example.test/a', { schemes: ['postgres'] }), `${NAME} does not hold a connection string that starts with postgres:// (each as "scheme://")`);
});

test('describe and the texts: each follows the name of the variable', () => {
  assert.equal(describe(NAME, STRING_TEXTS.noUser), `${NAME} names no user; the target needs "credentials.user" and "credentials.password"`);
  assert.equal(describe(NAME, STRING_TEXTS.noPassword), `${NAME} holds no password; add "credentials.password" to the target`);
  assert.equal(describe(NAME, STRING_TEXTS.noDatabase), `${NAME} names no database; add "database" to the target`);
  assert.equal(describe('SHOP_CACHE_URI', STRING_TEXTS.userWithoutPassword), 'SHOP_CACHE_URI names a user without a password; add "credentials.password" to the target');
  assert.equal(describe(NAME, STRING_TEXTS.tlsUnknown), `${NAME} sets a TLS option that ksproxy cannot read; name "tls" on the target`);
  assert.equal(describe(NAME, otherScheme(['redis'])), `${NAME} does not hold a connection string that starts with redis:// (each as "scheme://")`);
  assert.equal(describe(NAME, optionRefused('host')), option('host'));
  assert.equal(describe(NAME, { error: STRING_TEXTS.loginTwice }), TWICE);
});

test('laterForm finds the forms that are left for later, and no URL', () => {
  assert.equal(laterForm('host=db.example.test dbname=shop'), true);
  assert.equal(laterForm('Server=db.example.test;Password=x'), true);
  assert.equal(laterForm('shop:x@tcp(db.example.test:3306)/shop'), true);
  assert.equal(laterForm('tcp(db.example.test)/shop'), true);
  assert.equal(laterForm('  {"host":"db.example.test"}'), true);
  assert.equal(laterForm('postgres://db.example.test/shop?sslmode=require'), false);
  assert.equal(laterForm('db.example.test'), false);
  assert.equal(laterForm(null), false);
});

test('optionKey compares names without case, "-" and "_"', () => {
  assert.equal(optionKey('Channel_Binding'), 'channelbinding');
  assert.equal(optionKey('ssl-mode'), 'sslmode');
  assert.equal(optionKey('VERIFY_CA'), optionKey('verify-ca'));
});

const read = (text, kind = PG) => result(text, kind);
const level = (text, kind = PG) => tlsAsked(read(text, kind)).level;

test('tlsAsked follows the whole table of section 3', () => {
  const base = 'postgres://shop:Zq7-made-up@db.example.test/shop';
  for (const value of ['disable', 'disabled', 'allow', 'prefer', 'preferred', 'false', '0', 'no', 'off', '', 'DISABLED', 'Preferred']) {
    assert.equal(level(`${base}?sslmode=${value}`), 'nothing', value);
  }
  assert.equal(level(base), 'nothing');
  for (const value of ['require', 'required', 'true', '1', 'yes', 'on', 'trust', 'accept_invalid_certs', 'skip-verify', 'REQUIRED', 'Skip_Verify']) {
    assert.equal(level(`${base}?sslmode=${value}`), 'require', value);
  }
  for (const value of ['verify-ca', 'verify-full', 'VERIFY_IDENTITY', 'strict', 'VERIFY_CA']) {
    assert.equal(level(`${base}?sslmode=${value}`), 'verify', value);
  }
  assert.equal(level(`${base}?sslaccept=strict`), 'verify');
  assert.equal(level(`${base}?sslaccept=accept_invalid_certs`), 'require');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?ssl-mode=VERIFY_IDENTITY', MY), 'verify');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?ssl-mode=PREFERRED', MY), 'nothing');
  // A yes value of a name that holds verify or check.
  assert.equal(level(`${base}?ssl_verify_cert=true`), 'verify');
  assert.equal(level(`${base}?ssl_check_hostname=1`), 'verify');
  assert.equal(level(`${base}?ssl_verify_cert=required`), 'verify');
  assert.equal(level(`${base}?ssl_verify_cert=false`), 'nothing');
  assert.equal(level(`${base}?ssl_verify_cert=skip-verify`), 'require');
  assert.equal(level('jdbc:mysql://db.example.test/shop?verifyServerCertificate=true', MY), 'verify');
  assert.equal(level('jdbc:mysql://db.example.test/shop?verifyServerCertificate=false', MY), 'nothing');
  // A yes value of the switches ssl and tls is read as a checked certificate, the stricter reading, in every scheme;
  // tls=skip-verify is not, and tls=preferred asks nothing.
  assert.equal(level('jdbc:postgresql://db.example.test/shop?ssl=true'), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?ssl=true', MY), 'verify');
  assert.equal(level('jdbc:mysql://db.example.test/shop?ssl=true', MY), 'verify');
  assert.equal(level(`${base}?ssl=true`), 'verify');
  assert.equal(level(`${base}?SSL=1`), 'verify');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?tls=true', MY), 'verify');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?tls=skip-verify', MY), 'require');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?tls=preferred', MY), 'nothing');
  assert.equal(level('jdbc:postgresql://db.example.test/shop?ssl=false'), 'nothing');
  // useSsl and useSSL are read as a checked certificate unless trustServerCertificate is set in a mariadb string.
  assert.equal(level('jdbc:mysql://db.example.test/shop?useSSL=true&requireSSL=true', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=true', MY), 'require');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?trustServerCertificate=1&useSSL=yes', MY), 'require');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=false', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=false&trustServerCertificate=true', MY), 'require');
  // A repeated trustServerCertificate trusts only when every value is yes.
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=true&trustServerCertificate=false', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=true&trust_server_certificate=1', MY), 'require');
  // trustServerCertificate counts as set only with true or 1 as written: any other value, also one that is yes elsewhere,
  // leaves the check of useSsl.
  for (const value of ['yes', 'on', 'TRUE', 'True']) {
    assert.equal(level(`jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=${value}`, MY), 'verify', value);
    assert.equal(level(`mariadb://shop:Zq7-made-up@db.example.test/shop?useSsl=true&trustServerCertificate=${value}`, MY), 'verify', value);
  }
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=true&trust_server_certificate=yes', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=true&trustServerCertificate=1', MY), 'require');
  // trustServerCertificate lowers useSsl only in a mariadb string: in jdbc:mysql and mysql:// useSSL is still read as a check.
  assert.equal(level('jdbc:mysql://db.example.test/shop?useSSL=true&trustServerCertificate=true', MY), 'verify');
  assert.equal(level('mariadb://shop:Zq7-made-up@db.example.test/shop?useSsl=true&trustServerCertificate=true', MY), 'require');
  assert.equal(level('mysql://shop:Zq7-made-up@db.example.test/shop?useSSL=true&trustServerCertificate=true', MY), 'verify');
  // In a jdbc: string an empty switch is not nothing: a jdbc driver may take an empty value as true, so ssl= and useSsl=
  // are read as yes. An empty file option is nothing there too, and an empty switch is nothing elsewhere.
  assert.equal(level('jdbc:postgresql://db.example.test/shop?user=u&password=p&ssl='), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=', MY), 'verify');
  assert.equal(level('jdbc:mariadb://db.example.test/shop?useSsl=&trustServerCertificate=', MY), 'unknown');
  assert.equal(level('jdbc:postgresql://db.example.test/shop?sslmode='), 'unknown');
  assert.equal(level('jdbc:mysql://db.example.test/shop?requireSSL=', MY), 'unknown');
  assert.equal(level('jdbc:postgresql://db.example.test/shop?sslrootcert=&sslcert='), 'nothing');
  assert.equal(level(`${base}?ssl=`), 'nothing');
  // A certificate file.
  assert.deepEqual(tlsAsked(read(`${base}?sslrootcert=system`)), { level: 'verify', caFile: false, clientCertificate: false });
  // Only system as written: System is a file of that name.
  assert.deepEqual(tlsAsked(read(`${base}?sslrootcert=System`)), { level: 'verify', caFile: true, clientCertificate: false });
  assert.deepEqual(tlsAsked(read(`${base}?sslrootcert=sys_tem`)), { level: 'verify', caFile: true, clientCertificate: false });
  assert.deepEqual(tlsAsked(read(`${base}?sslrootcert=/etc/ca.pem`)), { level: 'verify', caFile: true, clientCertificate: false });
  assert.deepEqual(tlsAsked(read('mysql://shop:Zq7-made-up@db.example.test/shop?ssl_ca=/etc/ca.pem', MY)), { level: 'verify', caFile: true, clientCertificate: false });
  assert.equal(level(`${base}?sslrootcert=`), 'nothing');
  // A client certificate, or a value that cannot be read.
  assert.deepEqual(tlsAsked(read(`${base}?sslcert=/etc/client.pem`)), { level: 'unknown', caFile: false, clientCertificate: true });
  assert.deepEqual(tlsAsked(read(`${base}?sslmode=require&sslkey=/etc/client.key`)), { level: 'unknown', caFile: false, clientCertificate: true });
  assert.equal(level(`${base}?sslcert=`), 'nothing');
  assert.equal(level(`${base}?sslmode=bogus`), 'unknown');
  assert.equal(level(`${base}?sslnegotiation=direct`), 'unknown');
  // The strongest counts, in any order.
  assert.equal(level(`${base}?sslmode=disable&sslmode=verify-full`), 'verify');
  assert.equal(level(`${base}?sslmode=verify-full&sslmode=require`), 'verify');
  assert.equal(level(`${base}?sslmode=bogus&sslmode=verify-full`), 'unknown');
  // Options that are not about TLS ask nothing, also sslsni, sslcompression and gsslib, whose names hold ssl.
  assert.equal(level(`${base}?connect_timeout=10&application_name=on`), 'nothing');
  for (const option of ['sslsni=1', 'sslsni=0', 'ssl_sni=bogus', 'sslcompression=1', 'SSLCompression=on', 'gsslib=gssapi', 'gsslib=sspi', 'gsslib=']) {
    assert.equal(level(`${base}?${option}`), 'nothing', option);
  }
  assert.equal(level(`${base}?sslmode=verify-full&sslsni=0`), 'verify');
  // rediss asks for a checked certificate; redis options count as everywhere.
  assert.equal(level('rediss://cache.example.test', RD), 'verify');
  assert.equal(level('redis://cache.example.test', RD), 'nothing');
  assert.equal(level('redis://cache.example.test?tls=true', RD), 'verify');
  assert.equal(level('rediss://cache.example.test?ssl_cert_reqs=none', RD), 'unknown');
});

test('isTlsOption: names that hold ssl, tls, cert, keystore or truststore, and the store options of the jdbc drivers', () => {
  assert.equal(isTlsOption('sslmode'), true);
  assert.equal(isTlsOption('usessl'), true);
  assert.equal(isTlsOption('tls'), true);
  assert.equal(isTlsOption('verifyservercertificate'), true);
  // Connector/J, MariaDB Connector/J and PgJDBC names without ssl or tls in them.
  for (const name of ['trustCertificateKeyStoreUrl', 'trustCertificateKeyStoreType', 'clientCertificateKeyStoreUrl', 'clientCertificateKeyStorePassword',
    'trustServerCertificate', 'keyStore', 'keyStoreType', 'trustStore', 'trustStorePassword', 'fallbackToSystemTrustStore', 'fallbackToSystemKeyStore',
    'fipsCompliantJsse', 'KeyManagerFactoryProvider', 'TrustManagerFactoryProvider', 'serverSslCert', 'sslfactory', 'enabledTLSProtocols']) {
    assert.equal(isTlsOption(optionKey(name)), true, name);
  }
  assert.equal(isTlsOption('connecttimeout'), false);
  assert.equal(isTlsOption('currentschema'), false);
  // libpq options whose names hold ssl, but which ask for no TLS.
  for (const name of ['sslsni', 'ssl_sni', 'sslcompression', 'gsslib']) assert.equal(isTlsOption(optionKey(name)), false, name);
});

test('tlsAsked: the store options of the jdbc drivers are unknown when set; trustServerCertificate asks for TLS without a check', () => {
  const base = 'jdbc:mysql://db.example.test/shop';
  for (const option of ['trustCertificateKeyStoreUrl=file:%2Fetc%2Ftrust.jks', 'clientCertificateKeyStoreUrl=file:%2Fk.p12', 'keyStore=%2Fk.jks',
    'trustStore=%2Ft.jks', 'fallbackToSystemTrustStore=true', 'fipsCompliantJsse=true', 'serverSslCert=%2Fs.pem']) {
    assert.equal(level(`${base}?${option}`, MY), 'unknown', option);
  }
  assert.equal(level(`${base}?keyStore=`, MY), 'nothing');
  assert.equal(level(`jdbc:mariadb://db.example.test/shop?trustServerCertificate=true`, MY), 'require');
  assert.equal(level(`jdbc:mariadb://db.example.test/shop?trustServerCertificate=false`, MY), 'nothing');
  assert.equal(level(`jdbc:mysql://db.example.test/shop?verifyServerCertificate=true`, MY), 'verify');
});

test('channelBinding: require, nothing, or unknown', () => {
  const base = 'postgres://shop:Zq7-made-up@db.example.test/shop';
  assert.equal(channelBinding(read(base)), 'nothing');
  assert.equal(channelBinding(read(`${base}?channel_binding=require`)), 'require');
  assert.equal(channelBinding(read(`${base}?Channel-Binding=REQUIRE`)), 'require');
  assert.equal(channelBinding(read(`${base}?channel_binding=prefer`)), 'nothing');
  assert.equal(channelBinding(read(`${base}?channel_binding=disable`)), 'nothing');
  assert.equal(channelBinding(read(`${base}?channel_binding=`)), 'nothing');
  assert.equal(channelBinding(read(`${base}?channel_binding=bogus`)), 'unknown');
  assert.equal(channelBinding(read(`${base}?channel_binding=bogus&channel_binding=require`)), 'unknown');
  assert.equal(channelBinding(read(`${base}?channel_binding=require&channel_binding=prefer`)), 'require');
});

test('unusedOptions and unusedNote: names from the fixed list, the others counted', () => {
  const base = 'postgres://shop:Zq7-made-up@db.example.test/shop';
  const unused = (query, used) => unusedOptions(read(`${base}?${query}`), used);
  assert.deepEqual(unused('schema=a&connection_limit=1&Zq7junk=x'), { known: ['schema', 'connection_limit'], others: 1 });
  assert.equal(unusedNote(unused('schema=a&connection_limit=1&Zq7junk=x')), ': not used: schema, connection_limit and 1 more');
  assert.equal(describe(NAME, unusedNote(unused('schema=a&connection_limit=1&Zq7junk=x'))), `${NAME}: not used: schema, connection_limit and 1 more`);
  assert.equal(unusedNote(unused('Connection-Limit=1&connection_limit=2')), ': not used: connection_limit');
  assert.equal(unusedNote(unused('pgbouncer=true&schema=x')), ': not used: pgbouncer and schema');
  // Two spellings with the same key: the note keeps the first one of the list.
  assert.equal(unusedNote(unused('connect_timeout=5')), ': not used: connect_timeout');
  assert.equal(unusedNote(unused('connectTimeout=5')), ': not used: connect_timeout');
  assert.equal(unusedNote(unused('Zq7junk=x')), ': not used: 1 option');
  assert.equal(unusedNote(unused('Zq7junk=x&other=y&other=z')), ': not used: 2 options');
  assert.equal(unusedNote(unusedOptions(read(base))), null);
  // TLS options and channel_binding are named unless the kind uses them.
  assert.deepEqual(unused('sslmode=require&sslcert=/x&channel_binding=require'), { known: ['sslmode', 'sslcert', 'channel_binding'], others: 0 });
  assert.deepEqual(unused('sslmode=require&sslcert=/x&channel_binding=require', { tls: true }), { known: ['channel_binding'], others: 0 });
  assert.deepEqual(unused('sslmode=require&channel_binding=require', { tls: true, channelBinding: true }), { known: [], others: 0 });
  // sslsni, sslcompression and gsslib are no TLS options: named, also when the kind uses the TLS options.
  assert.deepEqual(unused('sslmode=require&sslsni=0&sslcompression=1&gsslib=gssapi', { tls: true }), { known: ['sslsni', 'sslcompression', 'gsslib'], others: 0 });
});

// The forms that hiddenParts must give for a password: as written, decoded, and the printed forms of both.
function assertHides(parts, values, forms = (value) => [JSON.stringify(value).slice(1, -1)]) {
  for (const value of values) {
    assert.ok(parts.includes(value), `${value} is not hidden`);
    for (const form of forms(value)) assert.ok(parts.includes(form), `${form} is not hidden`);
  }
}

test('hiddenParts gives the password as written and decoded, their printed forms, and the whole string', () => {
  const text = 'postgres://shop:Zq7%5C%22made@db.example.test/shop';
  const parts = hiddenParts(text);
  assertHides(parts, ['Zq7%5C%22made', 'Zq7\\"made', text]);
  assert.ok(parts.includes('Zq7\\\\\\"made'));
  assert.ok(!parts.includes('shop'));
  assert.ok(!parts.includes(''));
  assert.equal(new Set(parts).size, parts.length);
  // The forms of mysql and redis.
  assertHides(hiddenParts(text, batchForms), ['Zq7\\"made', text], batchForms);
  const accented = 'redis://default:Zq7%C3%A9@cache.example.test';
  assertHides(hiddenParts(accented, (value) => [escapeText(value)]), ['Zq7%C3%A9', 'Zq7\u00e9'], (value) => [escapeText(value)]);
  assert.ok(hiddenParts(accented, (value) => [escapeText(value)]).includes('Zq7\\xc3\\xa9'));
});

test('hiddenParts: Neon, jdbc options, option names spelled with escapes, and other forms', () => {
  assertHides(hiddenParts('postgres://shop:endpoint=ep-cool-1;Zq7-made-up@ep-cool-1.example.test/shop'), ['endpoint=ep-cool-1;Zq7-made-up', 'Zq7-made-up']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&password=Zq7%2Bmade'), ['Zq7%2Bmade', 'Zq7+made']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&pass%77ord=Zq7-made-up'), ['Zq7-made-up']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&%70assword=Zq7-made-up'), ['Zq7-made-up']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?PASS_WORD=Zq7-made-up'), ['Zq7-made-up']);
  assertHides(hiddenParts('postgres://db.example.test/shop?sslpassword=Zq7-key@pass&sslmode=require'), ['Zq7-key@pass']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?pass%E9word=Zq7-made-up&x%=Zq7-other'), []);
  assertHides(hiddenParts('host=db.example.test user=shop password=Zq7-made-up'), ['Zq7-made-up']);
  assertHides(hiddenParts('Server=db.example.test;User ID=shop;Pwd=Zq7-made-up;'), ['Zq7-made-up']);
  assertHides(hiddenParts('cache.example.test:6380,password=Zq7-made-up,ssl=True'), ['Zq7-made-up']);
  assertHides(hiddenParts('shop:Zq7-made-up@tcp(db.example.test:3306)/shop'), ['Zq7-made-up']);
  assertHides(hiddenParts('postgres://db.example.test/shop?api_token=Zq7-tok&client_secret=Zq7-sec#'), ['Zq7-tok', 'Zq7-sec']);
  assert.ok(!hiddenParts('postgres://shop@db.example.test/shop?application_name=Zq7-name').includes('Zq7-name'));
});

test('hiddenParts: a string that the reader accepts gives the passwords it reads and the secret options, no guess from other options', () => {
  const mysql = 'mysql://shop:Zq7-made-up@db.example.test/shop?passwordCharacterEncoding=UTF-8&sslpassword=Zq7-key&api_token=Zq7-tok';
  const parts = hiddenParts(mysql);
  assertHides(parts, ['Zq7-made-up', 'Zq7-key', mysql]);
  for (const value of ['UTF-8', 'Zq7-tok']) assert.ok(!parts.includes(value), value);
  const jdbc = 'jdbc:mysql://db.example.test/shop?user=shop&password=Zq7-made-up&passwordCharacterEncoding=UTF-8';
  assertHides(hiddenParts(jdbc), ['Zq7-made-up']);
  assert.ok(!hiddenParts(jdbc).includes('UTF-8'));
  // A string that the reader refuses keeps the guesses: here a raw "#".
  assertHides(hiddenParts(`${mysql}#`), ['UTF-8', 'Zq7-key', 'Zq7-tok']);
});

test('hiddenParts: the value of each option that holds a secret, as written and decoded, at any length, in a string the reader accepts', () => {
  const options = ['sslpassword', 'trustCertificateKeyStorePassword', 'clientCertificateKeyStorePassword', 'keyStorePassword',
    'trustStorePassword', 'password1', 'password2', 'password3'];
  options.forEach((name, index) => {
    const text = `jdbc:mysql://db.example.test/shop?user=shop&password=Zq7-made-up&${name}=Zq7%2B${index}%40k`;
    assert.equal(readConnectionString(text, { ...MYSQL_STRINGS, jdbc: true }).error, undefined, name);
    assertHides(hiddenParts(text), ['Zq7-made-up', `Zq7%2B${index}%40k`, `Zq7+${index}@k`]);
  });
  // Every spelling of the name, as optionKey compares them; a value of one or two characters too; an empty one is not a part.
  for (const name of ['SSLPassword', 'ssl_password', 'trust-store-password', 'Password_1']) {
    assert.ok(hiddenParts(`postgres://shop:Zq7-made-up@db.example.test/shop?${name}=k9`).includes('k9'), name);
  }
  assertHides(hiddenParts('postgres://shop:Zq7-made-up@db.example.test/shop?sslpassword=%41'), ['%41', 'A']);
  // A raw "+", which some drivers read as a space: both readings are hidden.
  assertHides(hiddenParts('jdbc:mysql://db.example.test/shop?user=shop&password=Zq7-made-up&trustStorePassword=ab+cd%2B7f'), ['ab+cd%2B7f', 'ab+cd+7f', 'ab cd+7f']);
  assertHides(hiddenParts('postgresql+psycopg2://shop:Zq7-made-up@db.example.test/shop?sslpassword=kx+7f3a'), ['kx+7f3a', 'kx 7f3a']);
  assert.ok(!hiddenParts('postgres://shop:Zq7-made-up@db.example.test/shop?sslpassword=&&sslmode=require').includes(''));
  // A name that is not on the list stays as it is: passwordCharacterEncoding, and an option that only ends in a digit.
  const other = hiddenParts('jdbc:mysql://db.example.test/shop?user=shop&password=Zq7-made-up&passwordCharacterEncoding=UTF-8&password4=Zq7-four&keyStoreType=PKCS12');
  for (const value of ['UTF-8', 'Zq7-four', 'PKCS12']) assert.ok(!other.includes(value), value);
});

test('hiddenParts: an encoded ";" is split after decoding, in the login and in a password option', () => {
  assertHides(hiddenParts('postgres://shop:endpoint%3Dep-cool-1%3BZq7-made-up@ep.example.test/shop'), ['Zq7-made-up', 'endpoint=ep-cool-1;Zq7-made-up']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&password=ab%3Bcdef'), ['ab%3Bcdef', 'ab;cdef', 'cdef']);
});

test('hiddenParts: a guess of less than 3 characters is left out, the password that is read never is', () => {
  const parts = hiddenParts('postgres://shop:Zq7-made-up@db.example.test/shop?pgbouncer_token_mode=1&api_token=ab');
  assert.ok(!parts.includes('1'));
  assert.ok(!parts.includes('ab'));
  assert.ok(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&password=ab').includes('ab'));
  assert.ok(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&password=a%3Bb').includes('a;b'));
});

test('hiddenParts: a password option broken by a raw "&" is hidden up to the next option', () => {
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?user=shop&password=Zq7&rest-pw'), ['Zq7&rest-pw']);
  assertHides(hiddenParts('jdbc:postgresql://db.example.test/shop?password=Zq7&rest-pw&user=shop'), ['Zq7&rest-pw']);
  assert.ok(!hiddenParts('jdbc:postgresql://db.example.test/shop?password=Zq7-made-up&user=shop').includes('Zq7-made-up&user=shop'));
});

test('hiddenParts stays fast and short for a long string', () => {
  // The texts are counted; time has only a generous bound over all three (a few ms each on a usual machine), so a slow
  // or busy machine does not fail it, while a blow-up in the time of a long string still does.
  const start = performance.now();
  const huge = `postgres://${'@:'.repeat(32760)}`;
  assert.deepEqual(hiddenParts(huge), [huge]);
  const most = `postgres://${'@:'.repeat((MAX_STRING_BYTES - 11) / 2 - 1)}@x`;
  assert.ok(Buffer.byteLength(most) <= MAX_STRING_BYTES);
  const parts = hiddenParts(most);
  assert.ok(parts.length < 20, String(parts.length));
  const options = `postgres://db.example.test/shop?${'password=Zq7-made-up?'.repeat(380)}`;
  assert.ok(Buffer.byteLength(options) <= MAX_STRING_BYTES);
  const optionParts = hiddenParts(options);
  assert.ok(optionParts.length < 200, String(optionParts.length));
  const took = performance.now() - start;
  assert.ok(took < 5000, `${Math.round(took)} ms`);
  // Over the limit: the text and its printed forms only.
  const quoted = `postgres://shop:Zq7"@db.example.test/${'a'.repeat(MAX_STRING_BYTES)}`;
  assert.deepEqual(hiddenParts(quoted), [quoted, quoted.replace('"', '\\"')]);
});

test('hiddenParts hides the likely pieces of a broken string, and never throws', () => {
  assertHides(hiddenParts('redis://default:1234?cd@cache.example.test:6379/0'), ['1234?cd', '1234']);
  assertHides(hiddenParts('postgres://shop:1234/cd@db.example.test/shop'), ['1234/cd', '1234']);
  assertHides(hiddenParts('postgres://shop:Zq7#made-up@db.example.test/shop'), ['Zq7#made-up', 'Zq7', 'made-up']);
  assertHides(hiddenParts('postgres://shop:Zq7@made-up@db.example.test/shop'), ['Zq7', 'Zq7@made-up', 'made-up']);
  assertHides(hiddenParts('postgres://shop:Zq7%made%41@db.example.test/shop'), ['Zq7%made%41', 'Zq7%madeA']);
  assertHides(hiddenParts('postgres://shop:Zq7%E9%41@db.example.test/shop'), ['Zq7%E9%41', 'Zq7%E9A']);
  assertHides(hiddenParts('postgres://shop:Zq7\tmade\n@db.example.test/shop'), ['Zq7\tmade\n']);
  // A short guess beside the password of the cut is left out; the password of the cut never is.
  assert.ok(!hiddenParts('postgres://shop:ab/c@db.example.test/shop').includes('ab'));
  assert.ok(hiddenParts('postgres://shop:ab@db.example.test/shop').includes('ab'));
  for (const value of [undefined, null, 42, {}, [], '', ':', '@', '://', 'a://:@', '%', 'postgres://', 'x@y', '\ud800', `postgres://${'@:'.repeat(5000)}`]) {
    assert.ok(Array.isArray(hiddenParts(value)), String(value));
  }
  assert.deepEqual(hiddenParts(undefined), []);
  assert.deepEqual(hiddenParts(''), []);
  assert.deepEqual(hiddenParts('db.example.test'), ['db.example.test']);
});

test('hiddenParts hides every password that the reader reads, in every string of the table', () => {
  for (const [text, kind] of READ) {
    const { password } = result(text, kind);
    const parts = hiddenParts(text);
    if (password !== '') assert.ok(parts.includes(password), text);
    assert.ok(parts.includes(text));
  }
});

test('the mongodb kind keeps uriPieces and passwordParts', () => {
  assert.equal(typeof uriPieces, 'function');
  assert.equal(typeof passwordParts, 'function');
});
