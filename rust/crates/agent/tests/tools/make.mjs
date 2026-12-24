// What the recorded answers of src/tools.js take from the kinds: their definitions, what they say about words for the
// reviewer and about text to scrub. Run from the repository: node rust/crates/agent/tests/tools/make.mjs
import fs from 'node:fs';
import zlib from 'node:zlib';
import { KINDS, kindByKey } from '../../../../../src/kinds/index.js';
import { scrubOutput } from '../../../../../src/tools.js';

const from = new URL('../../../../answers/tools.jsonl.gz', import.meta.url);
const words = {};
const texts = {};
const kube = kindByKey('kubernetes');
const real = kube.scrubText.bind(kube);
kube.scrubText = (text, targets) => {
  const out = real(text, targets);
  if (targets.length > 0) texts[JSON.stringify([text, targets])] = out;
  return out;
};
for (const line of zlib.gunzipSync(fs.readFileSync(from)).toString().split('\n')) {
  if (line === '') continue;
  const call = JSON.parse(line);
  if (call.f === 'reviewRoute' || call.f === 'reviewWordsProblem') {
    const [key, second] = call.a;
    const argv = call.f === 'reviewRoute' ? second.argv : second;
    if (!Array.isArray(argv)) continue;
    const kind = kindByKey(key);
    if (kind === undefined) continue;
    words[JSON.stringify([key, argv])] = [kind.wordsNotForReview?.(argv) ?? null, kind.notForReview?.(argv) ?? null];
  }
  // The text that scrubText of a kind gets is what the folders leave: it is noted while the JavaScript runs.
  if (call.f === 'scrubOutput') scrubOutput(...call.a);
}
const kinds = KINDS.map((kind) => ({
  key: kind.key, flag: kind.flag ?? null, label: kind.label, word: kind.word, noun: kind.noun, countNoun: kind.countNoun,
  tool: [kind.tool.name, kind.tool.nameKey, kind.tool.detailKey], definition: kind.tool.definition, listed: kind.tool.listed !== false, brokered: kind.brokered === true,
}));
fs.writeFileSync(new URL('kinds.json.gz', import.meta.url), zlib.gzipSync(JSON.stringify({ kinds, words, texts }), { level: 9 }));
