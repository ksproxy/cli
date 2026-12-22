// Gives the values of the recorded lines that change from run to run fixed ones, and writes all lines once, sorted,
// into one file, so that the replay reads the same file after two recordings. Usage: rename.mjs RECORDED-DIR OUT-FILE
import fs from 'node:fs';
import path from 'node:path';

const [from, to] = process.argv.slice(2);

// A folder of mkdtemp: its prefix, then six letters and digits picked at random. The prefixes are those of ksproxy
// (ks-, ksp-, ksproxy-) and of the folders that tests make inside them.
const NAME = /(?<![A-Za-z0-9])(?:ks[a-z]*(?:-[a-z0-9]+)*|empty|bin|roomy|pack|folder)-[A-Za-z0-9]{6}(?![A-Za-z0-9_])/g;
// Names of this form that are written out in ksproxy, its tests or record.sh.
const WRITTEN = /-(?:record|tunnel|nobody)$|^(?:empty|bin|roomy|pack|folder)-(?:[a-z]{6}|tmp\d{3})$/;

const lines = fs.readdirSync(from).flatMap((file) => fs.readFileSync(path.join(from, file), 'utf8').split('\n').filter(Boolean));

// The names are collected from all lines first, where they stand in a path: a line may hold the name of a folder alone.
const temps = new Set(lines.flatMap((line) => [...line.matchAll(NAME)]
  .filter((x) => line[x.index - 1] === '/' && !WRITTEN.test(x[0])).map((x) => x[0])));

// The folders of one line are numbered as they appear, so that two different ones stay different. A new name is as long
// as the old one, so that a text that was cut at a length is still cut at the same place.
function rename(line) {
  const given = new Map();
  return line.replace(NAME, (name) => {
    if (!temps.has(name)) return name;
    if (!given.has(name)) given.set(name, `${name.slice(0, -6)}tmp${String(given.size + 1).padStart(3, '0')}`);
    return given.get(name);
  });
}

const all = [...new Set(lines.map(rename))].sort();
fs.writeFileSync(to, `${all.join('\n')}\n`);
console.log(`lines ${lines.length}, after renaming ${all.length}, temporary folders ${temps.size}`);
