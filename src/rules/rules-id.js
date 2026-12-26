import crypto from 'node:crypto';

// The version id of the rules of a target, and the place of the rule that decided a call, as a call entry of the log
// keeps them (ruleAt, rulesVersion). Pure: no file is read here. The process that decides a call (ksproxy mcp for
// ssh, kubernetes and local, start for a brokered kind) computes the id from the target it decides with, and start
// writes the same id into the rules history (src/rules/rules-history.js), which only shows rules and never decides.

// The length of a version id: the first hex characters of the sha256.
export const ID_LENGTH = 16;
export const ID_RE = /^[0-9a-f]{16}$/;

// A value as JSON with the keys of every object sorted, whatever their order in the file, and nothing cut. A value that
// JSON has no text for (undefined, a function) is written null, as JSON writes it in a list.
export function canonicalJson(value) {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${canonicalJson(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value) ?? 'null';
}

// The block list as it is hashed: a list, [] when the target has none (a record leaves out an empty block).
export const blockList = (block) => (Array.isArray(block) ? block : []);

// The version id of the rules of a target of a kind (its key, such as ssh): the first ID_LENGTH hex characters of the
// sha256 of canonicalJson([kind, allow, block]). allow may be "any". Only allow and block count: two targets with the
// same kind and lists have the same id, and lists that come back give their old id again.
export function rulesId(kind, allow, block) {
  return crypto.createHash('sha256').update(canonicalJson([kind, allow, blockList(block)])).digest('hex').slice(0, ID_LENGTH);
}

// The id of a target object, kept by the object: a brokered call decides on the same object again and again.
const ids = new WeakMap();
export function targetRulesId(kind, target) {
  if (!ids.has(target)) ids.set(target, rulesId(kind, target.allow, target.block));
  return ids.get(target);
}

// The forms of ruleAt with no index.
const BARE = ['any', 'programs', 'none', 'reader'];

// The rule that decided a call, from the decision of its kind made while marking (src/rules/allowlist.js marked), or null
// when the decision says nothing that fits:
//   allow[N]        the rule allow[N] allowed it
//   block[N]        the rule block[N] refused it
//   any             the allowlist is "any"
//   programs        a program of the programs list of a local target allowed it
//   none            no rule matched (or the list is empty, or a regex rule ran out of time)
//   check allow[N]  a check of ksproxy refused it under the rule allow[N], which matched
//   check           a check of ksproxy refused it with no rule that matched, or before the rules (a target that is not
//                   usable)
//   reader          the call could not be read (its characters, its shape)
// The trace gives it (by and at). A decision without a trace, which a kind makes on a path that does not mark: an
// allowed one by the text of its rule in allow ("any" for any), a refused one check.
export function ruleAtOf(decision, allow) {
  const { trace } = decision;
  if (trace !== null && typeof trace === 'object') {
    const { by, at } = trace;
    const index = Number.isInteger(at) && at >= 0 ? at : null;
    if ((by === 'allow' || by === 'block') && index !== null) return `${by}[${index}]`;
    if (by === 'check') return index === null ? 'check' : `check allow[${index}]`;
    return BARE.includes(by) ? by : null;
  }
  if (!decision.allowed) return 'check';
  if (decision.rule === 'any') return 'any';
  const index = Array.isArray(allow) ? allow.indexOf(decision.rule) : -1;
  return index === -1 ? null : `allow[${index}]`;
}

// ruleAt of a call that a reviewer approved.
export const REVIEW_AT = 'review';

// The list and the index that a ruleAt names, { list: 'allow' | 'block', index }, or null for a form with no index.
const PLACE_RE = /^(allow|block|check allow)\[(\d{1,6})\]$/;
export function ruleAtPlace(ruleAt) {
  const match = typeof ruleAt === 'string' ? PLACE_RE.exec(ruleAt) : null;
  if (match === null) return null;
  return { list: match[1] === 'block' ? 'block' : 'allow', index: Number(match[2]) };
}
