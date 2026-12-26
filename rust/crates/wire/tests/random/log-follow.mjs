// What another process does to a log between two looks of the follower (src/log-follow.js), at random, and the entries
// that it gives after each step: [entry, number of the file in the order seen, offset], whether the log is there, and
// how many rotated files. The timer and the clock of the follower are held here.
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

let tick = null;
let clock = 0;
globalThis.setInterval = (fn) => { tick = fn; return 1; };
globalThis.clearInterval = () => {};
const realNow = Date.now;
const { startFollower } = await import(pathToFileURL(path.join(tree, 'src/log/log-follow.js')));
const { rotatedLogs } = await import(pathToFileURL(path.join(tree, 'src/log/audit.js')));
const { below, one, chance } = dice(20260104);
const root = temp('kw-');
const OTHERS = ['audit-20261201-000000.log', 'audit-20261202-000000.log'];
const lines = [];
let n = 0;

// Pieces of a log, each [base64, how many times].
function bytes() {
  const b64 = (text) => Buffer.from(text, 'latin1').toString('base64');
  const u8 = (text) => Buffer.from(text).toString('base64');
  const whole = () => { n += 1; return [u8(`{"n":${n}${chance(0.2) ? ',"t":"é中😀"' : ''}}\n`), 1]; };
  const out = [];
  for (let i = below(4); i >= 0; i -= 1) {
    const kind = below(1000);
    if (kind < 650) out.push(whole());
    else if (kind < 740) { n += 1; out.push([u8(`{"n":${n}`), 1]); } else if (kind < 830) out.push([u8('}\n'), 1]);
    else if (kind < 910) out.push([u8(one(['\n', ' \n', '\u00a0\n', 'no json\n', '7\n', 'null\n', '[1]\n', '\r\n', '"a\\u0000"\n'])), 1]);
    else if (kind < 960) out.push([b64(one(['{"b":"\xff\xe2\x82"}\n', '\xc3', '"\xf0\x9f'])), 1]);
    else if (kind < 990) out.push([u8('{"p":"'), 1], [u8('x'), one([65520, 65529, 65530, 65536, 100000, 300000])], [u8('"}\n'), 1]);
    else if (kind < 996) out.push([u8('"'), 1], [u8('y'), one([1048574, 1048575, 1048570, 1100000])], [u8('"\n'), 1]);
    else out.push([u8('z'), one([1048576, 1048577, 1200000])]);
  }
  return out;
}

for (let c = 0; c < 2000; c += 1) {
  const dir = path.join(root, String(c));
  fs.mkdirSync(path.join(dir, 'kept'), { recursive: true });
  const at = (name) => path.join(dir, name);
  const log = 'audit.log';
  const got = [];
  const seen = [];
  const steps = [];
  const answers = [];
  let kept = 0;
  let fresh = [];
  let follower = null;
  clock = realNow();
  const limit = chance(0.35) ? one([1, 60, 400, 200000]) : null;
  const run = (step, work) => {
    fresh = [];
    work();
    steps.push(step);
    answers.push([fresh, fs.existsSync(at(log)), rotatedLogs(dir).length]);
  };
  const append = (name) => {
    const pieces = bytes();
    run(['append', name, pieces], () => {
      const isNew = !fs.existsSync(at(name));
      fs.appendFileSync(at(name), Buffer.concat(pieces.flatMap(([text, times]) => (times === 1 ? [Buffer.from(text, 'base64')]
        : [Buffer.alloc(times, Buffer.from(text, 'base64'))]))));
      if (isNew) {
        kept += 1;
        fs.linkSync(at(name), at(`kept/${kept}`));
      }
    });
  };
  const isFile = (name) => fs.existsSync(at(name)) && fs.statSync(at(name)).isFile();
  if (chance(0.8)) append(log);
  const onEntry = (entry, place) => {
    const id = `${place.dev}:${place.ino}`;
    if (!seen.includes(id)) seen.push(id);
    fresh.push([entry, seen.indexOf(id), place.offset]);
    got.push(entry);
  };
  const byPlace = isFile(log) && chance(0.4);
  const offset = one([0, 0, 0, 5, 30, isFile(log) ? fs.statSync(at(log)).size : 0]);
  run(byPlace ? ['start', null, log] : ['start', offset], () => {
    const st = byPlace ? fs.statSync(at(log)) : null;
    follower = startFollower(at(log), onEntry, byPlace ? { dev: st.dev, ino: st.ino, offset: st.size } : offset, 20, limit ?? Infinity);
  });
  Date.now = () => clock;
  for (let i = 3 + below(12); i > 0; i -= 1) {
    const kind = below(20);
    if (kind < 7) run(['tick', limit], () => tick());
    else if (kind < 12) { if (!fs.existsSync(at(log)) || isFile(log)) append(log); } else if (kind < 14) {
      const name = one(OTHERS);
      if (isFile(log) && !fs.existsSync(at(name))) run(['rename', log, name], () => fs.renameSync(at(log), at(name)));
    } else if (kind === 14) {
      const name = one(OTHERS);
      if (isFile(name)) append(name);
    } else if (kind === 15) {
      if (isFile(log)) run(['remove', log], () => fs.rmSync(at(log)));
    } else if (kind === 16) {
      const size = below(80);
      if (isFile(log)) run(['truncate', log, size], () => fs.truncateSync(at(log), size));
    } else if (kind === 17) {
      if (!fs.existsSync(at(log))) run(['folder', log], () => fs.mkdirSync(at(log)));
      else if (!isFile(log)) run(['nofolder', log], () => fs.rmdirSync(at(log)));
    } else if (kind === 18) {
      const ms = one([100, 1000, 1999, 2000, 2001]);
      run(['wait', ms], () => { clock += ms; });
    } else {
      // A writer that had the file open before the follower renamed it.
      const own = rotatedLogs(dir).filter((name) => !OTHERS.includes(name));
      n += 1;
      const text = `{"n":${n},"late":1}\n`;
      if (own.length > 0) run(['late', text], () => fs.appendFileSync(at(own[0]), text));
    }
  }
  run(['stop'], () => follower.stop());
  Date.now = realNow;
  lines.push({ steps, got: answers });
}
pack('log-follow', lines);
