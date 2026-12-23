// Random answers of a browser and of a token address for src/kinds/mcp/browser-login.js, with what the Node version
// makes of them.
//
//   node browser.mjs OUT.jsonl.gz SEED PASTES TARGETS BODIES ADDRESSES
//
// Each line is [function, arguments, answer]. In a pasted address or a request target, {P} stands for the port of the
// listener, which each side fills in. An answer of "pasted" or "target" is null for one that is not the answer of the
// login.
import fs from 'node:fs';
import net from 'node:net';
import zlib from 'node:zlib';
import { authorizeAddress, listenForAnswer, readTokens } from '../../../../../src/kinds/mcp/browser-login.js';
import { loginUrlProblem } from '../../../../../src/kinds/mcp/oauth-http.js';

const [out, seedText = 'seed', ...counts] = process.argv.slice(2);
const [pastes = 8000, targets = 3000, bodies = 8000, addresses = 4000] = counts.map(Number);
let seed = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  seed = (seed + 0x6d2b79f5) >>> 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const many = (max, list, join = '') => Array.from({ length: Math.floor(random() * (max + 1)) }, () => pick(list)).join(join);

const STATE = 'S-tate_1';
const ISSUER = 'http://127.0.0.1:1/i';
const ORIGINS = ['http://127.0.0.1:{P}', 'HTTP://127.0.0.1:{P}', 'http://127.1:{P}', 'http://2130706433:{P}', 'http://0x7f.0.0.1:{P}', 'http:\\\\127.0.0.1:{P}', 'http:127.0.0.1:{P}', 'http:/127.0.0.1:{P}', 'http://user@127.0.0.1:{P}', 'http://127.0.0.1.:{P}', 'http://１２７.0.0.1:{P}', 'http://localhost:{P}', 'https://127.0.0.1:{P}', 'http://127.0.0.1', 'http://127.0.0.1:1', 'http://[::1]:{P}', '//127.0.0.1:{P}', '127.0.0.1:{P}', 'blob:http://127.0.0.1:{P}', 'http://evil.example.com', 'http://127.0.0.1:{P}@evil.example.com'];
const PATHS = ['/callback', '/callback', '/callback', '/callback/', '/Callback', '/x/../callback', '/./callback', '/%2e/callback', '/x/%2E%2e/callback', '\\callback', '//callback', '/%63allback', '/callback%2F', '/callback/.', '/call\tback', '', '/', '/other', '/callback;x', '/\\127.0.0.1/callback'];
const KEYS = ['state', 'state', 'code', 'code', 'iss', 'error', 'st%61te', 'State', 'x', '', 'c%6Fde', 'sta+te'];
const VALUES = [STATE, STATE, STATE, 'S-tate%5F1', 'S%2Dtate_1', 's-tate_1', `${STATE} `, `${STATE}+`, '', 'c1', 'a+b%20c', '%', '%zz', '%C3', '%00', ISSUER, encodeURIComponent(ISSUER), `${ISSUER}/`, 'access_denied', '<script>', 'é', '\u001b[2J', 'a'.repeat(70), '=', '%3D%26', '%26state%3Dx', ';'];
const query = () => Array.from({ length: Math.floor(random() * 5) }, () => (chance(0.15) ? pick(KEYS) : `${pick(KEYS)}=${pick(VALUES)}`)).join(pick(['&', '&', '&', '&&', ';']));
const likely = () => {
  const parts = [`state=${pick([STATE, STATE, STATE, pick(VALUES)])}`, chance(0.7) ? `code=${pick(VALUES)}` : '', chance(0.6) ? `iss=${pick([encodeURIComponent(ISSUER), ISSUER, pick(VALUES)])}` : '', chance(0.2) ? `error=${pick(VALUES)}` : '', chance(0.3) ? query() : ''];
  return parts.filter(Boolean).sort(() => random() - 0.5).join('&');
};
const address = () => `${chance(0.6) ? ORIGINS[0] : pick(ORIGINS)}${chance(0.7) ? '/callback' : pick(PATHS)}${chance(0.95) ? '?' : ''}${chance(0.75) ? likely() : query()}${chance(0.1) ? `#${likely()}` : ''}`;
const PADS = ['', '', '', ' ', '  ', '\t', '\n', ' ', '﻿', '\u0000', '　', '\u001f'];

const lines = [];
const put = (name, args, answer) => lines.push(JSON.stringify([name, args, answer]));

const listener = await listenForAnswer({ port: 0 });
const port = new URL(listener.redirectUri).port;
const fill = (text) => text.split('{P}').join(port);
for (let i = 0; i < pastes; i += 1) {
  const typed = `${pick(PADS)}${address()}${pick(PADS)}`;
  const issRequired = chance(0.5);
  const stop = new AbortController();
  let asked = 0;
  const terminal = {
    canAsk: true,
    note() {},
    ask: async () => {
      asked += 1;
      if (asked === 1) return { value: fill(typed) };
      stop.abort();
      return { cancelled: true };
    },
  };
  const got = await listener.wait({ state: STATE, issuer: ISSUER, issRequired, terminal, signal: stop.signal });
  put('pasted', [typed, issRequired], asked === 1 || got.code !== undefined ? got : null);
}

// Request targets as they go on the wire: no space and no control character, and ASCII alone.
const wire = (text) => text.replace(/[^\x21-\x7e]/g, '');
const status = (target) => new Promise((resolve) => {
  const socket = net.connect(Number(port), '127.0.0.1');
  let read = '';
  socket.on('data', (chunk) => { read += chunk; });
  socket.on('error', () => {});
  socket.on('close', () => resolve(Number(read.split(' ')[1] ?? 0)));
  socket.write(`GET ${target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n`);
});
const TARGETS = ['/callback', '/callback', '/callback/', '/x/../callback', '//127.0.0.1:{P}/callback', '//evil/callback', '/\\127.0.0.1:{P}/callback', '/\\evil/callback', 'http://127.0.0.1:{P}/callback', 'http://evil/callback', '*', 'callback', '/%2e/callback', '/CALLBACK', '//callback'];
for (let i = 0; i < targets; i += 1) {
  const target = wire(`${pick(TARGETS)}?${chance(0.8) ? likely() : query()}${chance(0.05) ? '#x' : ''}`);
  const issRequired = chance(0.5);
  const stop = new AbortController();
  const waiting = listener.wait({ state: STATE, issuer: ISSUER, issRequired, signal: stop.signal });
  const answered = await status(fill(target));
  stop.abort();
  const got = await waiting;
  put('target', [target, issRequired], answered === 200 ? got : null);
}
await listener.close();

const TOKENS = ['at-1', 'at-1', 'at-1', '', 'a b', 'a\nb', 'é', 'tnt-MARKER', 'x-tnt-MARKER-y', 'MARKER', 7, null, true, [], {}, '~!'];
const EXPIRES = [3600, 3600, 1, 0, -1, -0, 1.5, 1e13, 1e300, 9007199254740991, 9007199254740992, 8640000000000, 8638203621599, 8638203621600, 8638203621601, '3600', '1', '0', '03600', '12345678901', '9999999999', ' 1', '1 ', '1e3', '0x10', '+1', '', null, true, [1], {}, '١'];
const KINDS = ['Bearer', 'bearer', 'BEARER', 'bEaReR', 'mac', 'Bearer ', '', 'BEARERİ', 'Beareｒ', null, 7];
const SCOPES = ['user:read', 'a', 'a', 'b"', 'c\\', '', ' ', '  ', 'x'.repeat(129), 'é', '!'];
const NOW = 1796378400000;
for (let i = 0; i < bodies; i += 1) {
  const body = {};
  if (chance(0.95)) body.access_token = chance(0.8) ? 'at-1' : pick(TOKENS);
  if (chance(0.95)) body.token_type = chance(0.8) ? 'Bearer' : pick(KINDS);
  if (chance(0.6)) body.refresh_token = chance(0.6) ? 'rt-1' : pick(TOKENS);
  if (chance(0.7)) body.expires_in = pick(EXPIRES);
  if (chance(0.5)) body.scope = chance(0.8) ? many(80, SCOPES, ' ') : pick([null, 7, ['a']]);
  const hidden = chance(0.2) ? [pick(['tnt-MARKER', 'MARKER', 'at-1', 'rt-1', ''])] : [];
  const whole = chance(0.03) ? pick([null, 'text', 7, [], [body]]) : body;
  const got = readTokens(whole, new Date(NOW), hidden);
  put('readTokens', [whole, hidden], got);
}

const HOSTS = ['auth.example.com', 'AUTH.Example.com', '127.0.0.1:8080', '[::1]', 'localhost', 'a.example.com:443', 'xn--nxasmq6b.example.com', 'ßa.example.com'];
const PARTS = ['/', '/authorize', '/a b', '/%2e%2e', '/..', '?', '?', '&', '=', 'x', 'state', 'scope', 'client_id', 'redirect_uri', '+', '%20', '%zz', '%C3%A9', 'é', '😀', '#', '"', "'", '<', '>', '\\', ';', '*', '~', '!', '(', ')', ',', '|', '^', '`', '{', '}'];
const TEXTS = ['', 'a', 'a b', 'a+b', 'é', '😀', '&=#?', '%41', '*-._~', "'()!", 'http://127.0.0.1:1/callback', '\t\n', 'x/y:z@w'];
let made = 0;
while (made < addresses) {
  const authorization = `${pick(['https://', 'http://', 'HTTPS://', 'https:', 'https:\\\\'])}${pick(HOSTS)}${many(10, PARTS)}`;
  if (loginUrlProblem(authorization) !== null) continue;
  made += 1;
  const given = {
    authorization, clientId: pick(TEXTS), redirectUri: pick(TEXTS), challenge: pick(TEXTS), state: pick(TEXTS), resource: pick(TEXTS), scopes: chance(0.3) ? [] : [pick(TEXTS), 'b'],
  };
  put('authorizeAddress', [given], authorizeAddress(given));
}

fs.writeFileSync(out, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
console.log(lines.length);
