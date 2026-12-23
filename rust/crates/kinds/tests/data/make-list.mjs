// What src/kinds/index.js gives for each kind, as tests/data/list.json: names, texts, tool, samples and which hooks
// the kind has. Run it from the folder rust: HOME=/nonexistent-ks/home node crates/kinds/tests/data/make-list.mjs
import fs from 'node:fs';
import { KINDS, cliName, secretFilesOf } from '../../../../../src/kinds/index.js';

const NAMES = ['key', 'flag', 'label', 'word', 'noun', 'countNoun'];
const TOOL = ['name', 'nameKey', 'detailKey', 'detailIsArray', 'detailShape', 'listed', 'definition'];
const TEXTS = ['toolBullet', 'backMessage', 'cutHint', 'closeLimit', 'closeMs', 'brokered', 'tunnelListener', 'tunnelRuns'];
// Ports that are taken, for freeSample: none, the ports of the samples, and those with the ones after them.
const TAKEN = [[], [8001, 8002], [8001, 8002, 8003, 8004, 8005]];

const pick = (from, keys) => Object.fromEntries(keys.filter((key) => from[key] !== undefined).map((key) => [key, from[key]]));

const kinds = KINDS.map((kind) => ({
  names: pick(kind, NAMES),
  cliName: cliName(kind),
  texts: pick(kind, TEXTS),
  tool: pick(kind.tool, TOOL),
  toolHooks: ['auditedDetail', 'detailText'].filter((name) => kind.tool[name] !== undefined),
  hooks: Object.keys(kind).filter((name) => typeof kind[name] === 'function').sort(),
  sample: kind.sample,
  freeSample: kind.freeSample === undefined ? null : TAKEN.map((taken) => [taken, kind.freeSample(new Set(taken))]),
  ports: kind.ports === undefined ? null : kind.ports(kind.sample),
  secretFiles: secretFilesOf(Object.fromEntries(KINDS.map((k) => [k.key, k === kind ? kind.sample : []]))),
}));
const file = new URL('list.json', import.meta.url);
fs.writeFileSync(file, `${JSON.stringify(kinds, null, 1)}\n`);
