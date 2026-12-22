// Gives the values of the recorded lines that change from run to run fixed ones, and writes all lines once, sorted,
// into one file, so that the replay reads the same file after two recordings. Usage: rename.mjs RECORDED-DIR OUT-FILE
import fs from 'node:fs';
import path from 'node:path';

const [from, to] = process.argv.slice(2);

// A folder of mkdtemp: its prefix, then six letters and digits picked at random. The prefixes are those of ksproxy
// (ks-, ksp-, ksproxy-) and of the folders that tests make inside them.
const NAME = /(?<![A-Za-z0-9])(?:ks[a-z]*(?:-[a-z0-9]+)*|empty|bin|cmd|roomy|pack|folder)-[A-Za-z0-9]{6}(?![A-Za-z0-9_])/g;
// Names of this form that are written out in ksproxy, its tests or record.sh.
const WRITTEN = /-(?:record|tunnel|nobody|S3CR3T)$|^(?:bin|cmd)-tmp\d{3}$/;

const read = fs.readdirSync(from).flatMap((file) => fs.readFileSync(path.join(from, file), 'utf8').split('\n').filter(Boolean));

// The counts of left out calls of all test files are added up: two equal ones must not become one line.
const COUNT = /"skip":"(?:overLimit|tooLong)","count":\d+\}$/;
const counts = new Map();
for (const line of read.filter((l) => COUNT.test(l))) {
  const { m, f, skip, count } = JSON.parse(line);
  const key = JSON.stringify({ m, f, skip });
  counts.set(key, (counts.get(key) ?? 0) + count);
}
const lines = read.filter((l) => !COUNT.test(l));
// Port numbers that are written out in ksproxy: of its sample inventory, and of MongoDB.
const REAL_PORTS = new Set(['16443', '16444', '27017']);

// The names are collected from all lines first, where they stand in a path: a line may hold the name of a folder alone.
const temps = new Set(lines.flatMap((line) => [...line.matchAll(NAME)]
  .filter((x) => line[x.index - 1] === '/' && !WRITTEN.test(x[0])).map((x) => x[0])));

// Other values of one run: process ids, ports, inodes and times of the run. Each is found where it can be told from
// other numbers. Those of one line are numbered as they appear, so that different ones stay different; times are
// numbered in their own order, so that an earlier one stays earlier.
const newest = Math.max(...fs.readdirSync(from).map((file) => fs.statSync(path.join(from, file)).mtimeMs));
const ofTheRun = (ms) => ms > newest - 3600000 && ms < newest + 60000;
const two = (n) => String(n).padStart(2, '0');

const VALUES = [
  {
    // "pid": 123, and the first argument of the functions that take a process id.
    find: /(?<="p?pid\\?":|\bpid |\/ks-(?:cl|fs)-(?=\d+-)|"f":"(?:pidAlive|pidGone|processStartTime|commandLine)","a":\[|"f":"signalEach","a":\[\[(?:\d+,)?|"f":"programsBelow","a":\[\{"\$":"map","v":\[\[)\d{3,7}(?![\d.])/g,
    fixed: (old, i) => String(10001 + i),
  },
  {
    // The ports of a proxy and of a tunnel that tests pick at random, from 10000 up.
    find: /(?<="(?:proxyPort|localPort)\\?":|"f":"portInUse","a":\[|"seenPorts":\{"\$":"set","v":\[(?:\d+,)*|\\"ports\\":\{\\"\d+\\":|--port\\",\\"|--port=)\d{5}(?!\d)/g,
    is: (old) => Number(old) <= 60999 && !REAL_PORTS.has(old),
    everywhere: true,
    fixed: (old, i) => String(40001 + i),
  },
  {
    // Other ports from 20000 up, picked by the system or by a test. The ends of the range of all ports stay.
    find: /(?<=(?:127\.0\.0\.1|localhost|\]):|"port\\?":|_PORT\\?":\\?"|\bport )\d{5}(?!\d)/g,
    is: (old) => Number(old) >= 20000 && Number(old) <= 60999 && !REAL_PORTS.has(old),
    everywhere: true,
    fixed: (old, i) => String(50001 + i),
  },
  {
    // The inode of a file: alone, and after the number of its device.
    find: /(?<="ino":|"stamp":"\d{4,}:|"r":"\d{4,}:|"f":"renamedFile","a":\["[^"]*",\d+,)\d+/g,
    fixed: (old, i) => String(10 ** (old.length - 1) + i + 1),
  },
  {
    find: /\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g,
    is: (old) => ofTheRun(Date.parse(old)),
    order: (old) => Date.parse(old),
    fixed: (old, i) => `2026-01-02T03:04:${two(i % 60)}.000Z`,
    // ksproxy shows the date and the time of a row apart. The tests run in UTC.
    also: (old, to) => [
      [new RegExp(`(?<![\\dT:])${old.slice(11, 19)}(?![\\d.:])`, 'g'), to.slice(11, 19)],
      [new RegExp(`(?<="date":")${old.slice(0, 10)}(?=")`, 'g'), to.slice(0, 10)],
    ],
  },
  {
    // Milliseconds since 1970, as of Date.now() and of the times of a file.
    find: /(?<![\d.])1[789]\d{11}(\.\d+)?(?!\d)/g,
    is: (old) => ofTheRun(Number(old)),
    order: Number,
    fixed: (old, i) => `${1790000000000 + i * 1000}${old.length > 13 ? '.5' : ''}`,
  },
  {
    // The name of a rotated log.
    find: /(?<=audit-)\d{8}-\d{6}/g,
    is: (old) => ofTheRun(Date.parse(old.replace(/(....)(..)(..)-(..)(..)(..)/, '$1-$2-$3T$4:$5:$6Z'))),
    order: (old) => Number(old.replace('-', '')),
    fixed: (old, i) => `20260102-0304${two(i % 60)}`,
  },
];

// The folders of one line are numbered as they appear. A text that was made upper case keeps that form.
const upper = new Set([...temps].map((name) => name.toUpperCase()));
const ANY_CASE = new RegExp(NAME.source, 'gi');

function rename(line) {
  const given = new Map();
  let out = line.replace(ANY_CASE, (name) => {
    const big = !temps.has(name) && upper.has(name);
    if (!temps.has(name) && !big) return name;
    const key = name.toUpperCase();
    if (!given.has(key)) given.set(key, `tmp${String(given.size + 1).padStart(3, '0')}`);
    return `${name.slice(0, -6)}${big ? given.get(key).toUpperCase() : given.get(key)}`;
  });
  // The number that the test runner gives its process.
  out = out.replace(/(?<="NODE_TEST_WORKER_ID":")\d+/g, '1');
  for (const { find, is = () => true, order, fixed, everywhere, also } of VALUES) {
    const found = [...new Set([...out.matchAll(find)].map((x) => x[0]).filter(is))];
    if (order) found.sort((x, y) => order(x) - order(y));
    if (found.length === 0) continue;
    const to = new Map(found.map((old, i) => [old, fixed(old, i)]));
    // A value found in its place may stand in the line a second time in another form, as in the arguments of a program.
    out = out.replace(everywhere ? /(?<![\d.])\d{5}(?![\d.])/g : find, (old) => to.get(old) ?? old);
    if (also) for (const [old, next] of to) for (const change of also(old, next)) out = out.replace(...change);
  }
  return out;
}

const sums = [...counts].map(([key, count]) => JSON.stringify({ ...JSON.parse(key), count }));
const all = [...new Set(lines.map(rename)), ...sums].sort();
fs.writeFileSync(to, `${all.join('\n')}\n`);
console.log(`lines ${lines.length}, after renaming ${all.length}, temporary folders ${temps.size}`);
