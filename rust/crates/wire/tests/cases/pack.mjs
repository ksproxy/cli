// The lines of every process, each once, in one packed file. A line that holds the folder of the recording is left out,
// since a path of another length would be cut at another place, and one with half of a surrogate pair, which Rust text
// cannot hold.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const [, , work, out] = process.argv;
const raw = path.join(work, 'raw');
const all = fs.readdirSync(raw).sort().flatMap((name) => fs.readFileSync(path.join(raw, name), 'utf8').split('\n').filter(Boolean));
const once = [...new Set(all)];
const kept = once.filter((line) => !line.includes(work) && !/(?<!\\)\\ud[89a-f][0-9a-f]{2}/i.test(line)).sort();
const ascii = (line) => line.replace(/[\u007f-\uffff]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
fs.writeFileSync(out, zlib.gzipSync(kept.map((line) => `${ascii(line)}\n`).join(''), { level: 9 }));
console.log(`${path.basename(out)}: ${all.length} recorded, ${once.length} different, ${kept.length} kept`);
