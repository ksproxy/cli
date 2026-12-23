// The texts that agentMdText takes from each kind (its bullet, its hint and the section of each target), for the
// sessions of the recorded answers. Run from the repository: node rust/crates/agent/tests/agent_md/make.mjs
import fs from 'node:fs';
import zlib from 'node:zlib';
import { KINDS, kindByKey } from '../../../../../src/kinds/index.js';

const from = new URL('../../../../answers/agent-md.jsonl.gz', import.meta.url);
const sections = {};
for (const line of zlib.gunzipSync(fs.readFileSync(from)).toString().split('\n')) {
  if (line === '') continue;
  const call = JSON.parse(line);
  if (call.f !== 'agentMdText') continue;
  for (const target of call.a[0].targets) sections[JSON.stringify(target)] = kindByKey(target.kind).agentSection(target);
}
const kinds = KINDS.map((kind) => ({
  key: kind.key, bullet: kind.toolBullet, hint: kind.cutHint ?? null, brokered: kind.brokered === true,
}));
fs.writeFileSync(new URL('kinds.json.gz', import.meta.url), zlib.gzipSync(JSON.stringify({ kinds, sections }), { level: 9 }));
