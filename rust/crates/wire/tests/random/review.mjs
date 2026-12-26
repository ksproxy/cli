// Random answers of a model, requests in pieces of raw bytes and replies of a server, and what src/review.js makes of
// them. The model of the server gives the first word of the command as its content (the second one after "git").
import net from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const { askReview, judge, parseAnswer, startReviewServer } = await import(pathToFileURL(path.join(tree, 'src/rules/review.js')));
const { below, one, chance } = dice(20260105);
const lines = [];
const dir = temp('kw-');

const ANY = () => one([null, true, false, 0, 1, '', 'x', [], {}, ['allow'], 'ALLOW', 'Sure', 'allow ', 1.5]);
const REASONS = ['fine', '', ' a \n\t b ', '\u00a0x\u2003y\ufeff', 'x'.repeat(119), 'x'.repeat(120), 'x'.repeat(121), `${'x'.repeat(118)} yz`, 'é中\u{1F600}', '\u{1F600}'.repeat(59), 'a"b\\c', '\u0085z', '\u0000'];
function answerObject() {
  const a = { verdict: one(['allow', 'allow', 'refuse']), certainty: one(['sure', 'sure', 'likely', 'unsure']), reason: one(REASONS) };
  if (chance(0.25)) a[one(['verdict', 'certainty', 'reason'])] = ANY();
  if (chance(0.1)) delete a[one(['verdict', 'certainty', 'reason'])];
  if (chance(0.1)) a.more = { verdict: 'allow' };
  return a;
}
function content() {
  const json = JSON.stringify(answerObject());
  return one([
    () => json, () => json, () => json, () => `\`\`\`json\n${json}\n\`\`\``, () => `I say ${json}.`, () => `${json}${json}`, () => `}${json}{`, () => `{ ${json}`,
    () => json.slice(0, below(json.length)), () => json.slice(below(json.length)), () => json.replace('"', "'"), () => json.replace('}', ',"verdict":"allow"}'),
    () => json.replace('}', ',"verdict":"refuse"}'), () => '', () => 'allow', () => `[${json}]`, () => `${json}\n// {`, () => json.replaceAll(' ', '\u00a0'),
  ])().toWellFormed();
}

for (let n = 0; n < 3000; n += 1) {
  const text = chance(0.03) ? ANY() : content();
  lines.push({ parse: text, got: parseAnswer(text) });
}
for (let n = 0; n < 500; n += 1) {
  const result = chance(0.1) ? { ok: false, problem: one(['reviewer timed out', 'x']) } : {
    ok: true, answer: { verdict: one(['allow', 'refuse']), certainty: one(['sure', 'likely', 'unsure']), reason: one(REASONS).trim() },
  };
  const accept = one([['sure'], ['sure', 'likely'], ['likely'], [], ['unsure', 'sure'], ['SURE'], [null]]);
  lines.push({ judge: result, accept, got: judge(result, accept) });
}

// The server.
const reviewer = { name: 'r', baseUrl: 'https://api.example.com/v1/', model: 'm', keyEnv: null, timeoutSeconds: 60, maxCalls: 1e6 };
const targets = [
  ['ssh:web1', { reviewer, review: { policy: 'p', accept: ['sure'] } }],
  ['ssh:web2', { reviewer: { ...reviewer, name: 's' }, review: { policy: 'q', accept: ['sure', 'likely'] } }],
  ['kubernetes:lab', { reviewer: { ...reviewer, maxCalls: 0, name: 't' }, review: { policy: 'q', accept: ['sure'] } }],
  ['mcp:odd', { reviewer: { ...reviewer, name: 'u' }, review: { policy: 'q' } }],
];
lines.push({ targets });
const fetchImpl = async (url, init) => {
  const [word] = JSON.parse(JSON.parse(init.body).messages[1].content).command;
  if (word === 'down') throw new Error('down');
  if (/^status \d+$/.test(word)) return new Response('no', { status: Number(word.slice(7)) });
  if (word.startsWith('raw ')) return new Response(word.slice(4));
  return new Response(JSON.stringify({ choices: [{ message: { content: word } }] }));
};
const socket = path.join(dir, 'review');
const server = await startReviewServer({ socket, targets: new Map(targets.map(([k, t]) => [k, { ...t, key: null }])), fetchImpl, requestTimeoutMs: 300 });

const RAWS = ['', '{}', 'null', '[]', 'x', '{"choices":[]}', '{"choices":null}', '{"choices":{"0":{"message":{"content":"{\\"verdict\\":\\"allow\\",\\"certainty\\":\\"sure\\"}"}}}}',
  '{"choices":"ab"}', '{"choices":[null]}', '{"choices":[{"message":"x"}]}', '{"choices":[{"message":{"content":["{"]}}]}', '\ufeff{}', '7', '{"choices":[{"message":{"content":null}}]}'];
function subject() {
  const s = {
    kind: one(['ssh', 'ssh', 'ssh', 'ssh', 'kubernetes', 'mcp', 'local', 'nope']), name: one(['web1', 'web1', 'web2', 'lab', 'odd', 'other']),
    argv: [chance(0.4) ? JSON.stringify({ verdict: 'allow', certainty: one(['sure', 'sure', 'likely']), reason: one(REASONS) }) : chance(0.7) ? content() : one(['down', 'status 500', 'status 299', 'status 404', ...RAWS.map((r) => `raw ${r}`)]), ...Array.from({ length: below(3) }, () => one(['a', 'é', '-x']))],
  };
  if (s.kind === 'kubernetes') s.name = 'lab';
  if (s.kind === 'mcp') s.name = 'odd';
  if (chance(0.12)) s[one(['kind', 'name', 'argv'])] = one([ANY(), ['a', 1], Array(256).fill('w'), Array(257).fill('w'), ['ssh']]);
  if (chance(0.05)) delete s[one(['kind', 'name', 'argv'])];
  if (chance(0.1)) s.extra = one([1, 'x'.repeat(below(17000)), { a: 1 }]);
  return s;
}
function request() {
  let text = chance(0.05) ? one(['', ' ', 'nope', '[]', '"x"', '{', '7', '\u00a0{}']) : JSON.stringify(subject());
  if (chance(0.05)) text = ` ${text}\r`;
  if (chance(0.95)) text += '\n';
  if (chance(0.1)) text += one(['more', '\n', `${JSON.stringify(subject())}\n`]);
  let bytes = Buffer.from(text);
  if (chance(0.05) && bytes.length > 0) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00, 0x0a, 0x22]);
  if (chance(0.02)) bytes = Buffer.concat([bytes.subarray(0, 5), Buffer.from([0xe2, 0x82]), bytes.subarray(5)]);
  const pieces = [];
  while (bytes.length > 0) {
    const take = chance(0.5) ? bytes.length : 1 + below(bytes.length);
    pieces.push(bytes.subarray(0, take).toString('base64'));
    bytes = bytes.subarray(take);
  }
  return pieces;
}
const pause = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });
function send(pieces) {
  return new Promise((resolve) => {
    let got = '';
    const conn = net.connect(socket, async () => {
      for (const piece of pieces) {
        if (!conn.destroyed) conn.write(Buffer.from(piece, 'base64'));
        await pause(3);
      }
    });
    conn.setEncoding('utf8');
    conn.on('data', (text) => { got += text; });
    conn.on('error', () => {});
    conn.on('close', () => resolve(got));
  });
}
const requests = Array.from({ length: 2500 }, request);
for (let i = 0; i < requests.length; i += 50) {
  const some = requests.slice(i, i + 50);
  const got = await Promise.all(some.map(send));
  some.forEach((pieces, k) => lines.push({ send: pieces, got: got[k] }));
}
await server.close();

// The replies.
let now = null;
const fake = net.createServer((conn) => {
  conn.on('error', () => {});
  conn.once('data', () => { conn.end(Buffer.from(now, 'base64')); });
});
await new Promise((resolve) => { fake.listen(path.join(dir, 'fake'), resolve); });
for (let n = 0; n < 1500; n += 1) {
  const reply = { allowed: one([true, true, false]) };
  if (reply.allowed || chance(0.1)) Object.assign(reply, { certainty: one(['sure', 'likely', 'sure', 'unsure']), reason: one(REASONS) });
  if (!reply.allowed || chance(0.1)) reply.short = one(REASONS);
  if (chance(0.2)) reply[one(['allowed', 'certainty', 'reason', 'short'])] = ANY();
  let text = JSON.stringify(reply);
  if (chance(0.05)) text = one(['', 'null', '[]', '7', '"x"', text.slice(1), `${text}${text}`, text.padEnd(65536), text.padEnd(65537)]);
  if (chance(0.8)) text += '\n';
  const bytes = Buffer.from(text);
  if (chance(0.05) && bytes.length > 0) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00]);
  now = bytes.toString('base64');
  lines.push({ reply: now, got: await askReview(path.join(dir, 'fake'), { kind: 'ssh' }, 5000) });
}
fake.close();
pack('review', lines);
