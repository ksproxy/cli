// Random targets, whole and broken, with random connection strings, and what connectionOf of the Node version makes of
// them. A line is as those of reader.mjs; where Node throws, the answer is the error with the text of the throw.
//
//   node connection.mjs SEED COUNT > OUT.jsonl
import { connectionOf, namedAddress } from '../../../../../src/kinds/engines/sql-connection.js';

const [seedText = 'seed', countText = '1000'] = process.argv.slice(2);

let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (list, max) => Array.from({ length: Math.floor(random() * (max + 1)) }, () => pick(list));

const SCHEMES = ['postgres://', 'postgresql://', 'mysql://', 'mariadb://', 'jdbc:postgresql://', 'jdbc:mysql://', 'postgresql+psycopg2://',
  'mysql+pymysql://', 'redis://', 'POSTGRES://', '', 'http://'];
const LOGINS = ['', 'u@', 'u:p@', 'agent_ro:s3cr3t-pass@', 'u:p%40ss@', 'u:@', ':p@', 'u%20x:p@', '-u:p@', 'u:p:q@', 'u:p w@', 'u:pässw@'];
const HOSTS = ['db1', 'db1.example.com', '192.0.2.7', '[2001:db8::1]', 'localhost', 'LOCALHOST.', '-h', 'h_1', 'a,b', '%2Ftmp', '', 'h@x'];
const PORTS = ['', '', ':5432', ':3306', ':0', ':70000', ':x'];
const PATHS = ['', '/', '/shop', '/shop_1.x', '/-d', '/a/b', '/a%20b', '/shop;x'];
const OPTIONS = ['sslmode=require', 'sslmode=verify-full', 'sslmode=disable', 'sslmode=prefer', 'sslmode=junk', 'ssl=true', 'useSSL=true',
  'ssl-mode=REQUIRED', 'ssl-mode=VERIFY_IDENTITY', 'sslrootcert=/ca.pem', 'sslrootcert=system', 'ssl_ca=/ca.pem', 'sslcert=/c.pem',
  'channel_binding=require', 'channel_binding=prefer', 'channel_binding=x', 'require_auth=md5', 'require_auth=!password,!md5',
  'require_auth=', 'require_auth=a', 'gssencmode=require', 'gssencmode=prefer', 'connect_timeout=5', 'application_name=a', 'user=x',
  'password=y', 'host=other', 'options=-c%20a', 'x=1', 'Password=z'];

function connectionString() {
  if (chance(0.04)) return pick(['', 'host=db1 user=u password=p', '{"a":1}', 'x'.repeat(9000), 'u:p@tcp(db1:3306)/d', ' postgres://u:p@db1/d', 'postgres://u:p@db1/d#f']);
  const options = some(OPTIONS, 3);
  return `${pick(SCHEMES)}${pick(LOGINS)}${pick(HOSTS)}${pick(PORTS)}${pick(PATHS)}${options.length > 0 ? `?${options.join('&')}` : ''}`;
}

const NAMES = ['DB_URL', 'DB_USER', 'DB_PASSWORD', 'OTHER'];
const JUNK = [null, 5, true, '', {}, [], ['DB_URL'], 'junk'];
const field = (target, key, good, keep = 0.85) => {
  if (chance(keep)) target[key] = good();
  else if (chance(0.6)) target[key] = pick(JUNK);
};

function target() {
  const t = {};
  field(t, 'kind', () => pick(['postgres', 'mysql']), 0.96);
  t.name = 'shop';
  field(t, 'host', () => pick([null, null, null, 'db1']));
  field(t, 'port', () => pick([null, null, 5432]));
  field(t, 'database', () => pick([null, null, 'shop', '']));
  field(t, 'user', () => pick([null, null, 'agent_ro', 'root']));
  field(t, 'passwordEnv', () => pick([null, null, 'DB_PASSWORD', 'DB_URL']));
  field(t, 'tls', () => pick(['prefer', 'require', 'verify']));
  field(t, 'caFile', () => pick([null, null, '/ca.pem']));
  if (chance(0.3)) t.client = pick(['mysql', 'mariadb', 'x']);
  if (chance(0.8)) field(t, 'uriEnv', () => 'DB_URL', 0.97);
  if (chance(0.3)) field(t, 'userEnv', () => 'DB_USER', 0.9);
  if (chance(0.8)) field(t, 'tlsNamed', () => chance(0.3));
  return t;
}

function secrets() {
  const s = {};
  if (chance(0.95)) s.DB_URL = connectionString();
  if (chance(0.8)) s.DB_USER = pick(['agent_ro', 'root', '-u', 'a b', '', 'x'.repeat(70), 'ü']);
  if (chance(0.8)) s.DB_PASSWORD = pick(['s3cr3t-pass', '', 'p w', 'a\\b']);
  if (chance(0.05)) s['5'] = connectionString();
  if (chance(0.05)) s.null = connectionString();
  return s;
}

const lines = [];
for (let n = 0; n < Number(countText); n += 1) {
  const t = JSON.parse(JSON.stringify(target()));
  const s = secrets();
  const tunnel = chance(0.3);
  let answer;
  try {
    answer = { r: connectionOf(t, s, { tunnel }) };
  } catch (err) {
    answer = { r: { error: err.message } };
  }
  lines.push(JSON.stringify(['connectionOf', [t, s, { tunnel }].map((a) => JSON.stringify(a)), JSON.stringify(answer)]));
  if (chance(0.1)) {
    lines.push(JSON.stringify(['namedAddress', [JSON.stringify(t)], JSON.stringify({ r: namedAddress(t) })]));
  }
}
process.stdout.write(`${lines.join('\n')}\n`);
