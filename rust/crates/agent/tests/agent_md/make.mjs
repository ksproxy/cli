// The texts that agentMdText takes from each kind (its bullet, its hint and the section of each target), for the
// sessions of the recorded answers. Run from the repository: node rust/crates/agent/tests/agent_md/make.mjs
import fs from 'node:fs';
import zlib from 'node:zlib';
import { KINDS, kindByKey } from '../../../../../src/kinds/index.js';
import { kindsOfSession } from '../../../../../src/kinds/own.js';

const from = new URL('../../../../answers/agent-md.jsonl.gz', import.meta.url);
const sections = {};
const own = {};
for (const line of zlib.gunzipSync(fs.readFileSync(from)).toString().split('\n')) {
  if (line === '') continue;
  const call = JSON.parse(line);
  if (call.f !== 'agentMdText') continue;
  const kinds = kindsOfSession(call.a[0]);
  for (const kind of kinds) if (kind.base !== undefined) own[kind.key] = { bullet: kind.toolBullet, hint: kind.cutHint };
  for (const target of call.a[0].targets) sections[JSON.stringify(target)] = kindByKey(target.kind, kinds).agentSection(target);
}
const kinds = KINDS.map((kind) => ({
  key: kind.key, flag: kind.flag ?? null, label: kind.label, word: kind.word, noun: kind.noun, countNoun: kind.countNoun,
  tool: [kind.tool.name, kind.tool.nameKey, kind.tool.detailKey], bullet: kind.toolBullet, hint: kind.cutHint ?? null, brokered: kind.brokered === true,
}));
fs.writeFileSync(new URL('kinds.json.gz', import.meta.url), zlib.gzipSync(JSON.stringify({ kinds, own, sections }), { level: 9 }));
