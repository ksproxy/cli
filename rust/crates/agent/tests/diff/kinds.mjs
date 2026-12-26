// The two test kinds of the comparison with Node: one that runs its program in ksproxy mcp and one that is brokered.
// tests/common/diff_kinds.rs is the same in Rust.
import { decide } from '../../../../../src/rules/allowlist.js';
import { tokenizeSshCommand } from '../../../../../src/rules/allowlist.js';
import { blockRefusal } from '../../../../../src/rules/block.js';

const list = (value) => (Array.isArray(value) ? value.filter((v) => typeof v === 'string') : []);

function judge(target, input) {
  let argv;
  try {
    argv = tokenizeSshCommand(input);
  } catch (err) {
    return { allowed: false, reason: err.message, short: err.short };
  }
  const allow = target.allow === 'any' ? 'any' : list(target.allow);
  const ruled = blockRefusal(argv, list(target.block)) ?? decide(argv, allow);
  return { ...ruled, argv, ...(argv.includes('nr') && !ruled.allowed ? { notReviewed: 'the fake kind says no' } : {}) };
}

const common = {
  wordsNotForReview: (argv) => (argv[0] === 'private' ? 'the fake words' : null),
  notForReview: (argv) => (argv[0] === 'hidden' ? 'the fake kind' : null),
  scrubDirs: (targets) => targets.flatMap((t) => list(t.dirs).map((dir) => ({ dir, label: '<d>' }))),
  decide: judge,
};

export const fake = {
  ...common,
  key: 'fake', word: 'fake', label: 'fake', noun: 'fake target', cutHint: 'read less',
  tool: { name: 'fake_exec', nameKey: 'target', detailKey: 'command', definition: { name: 'fake_exec', inputSchema: { type: 'object', properties: { target: { type: 'string' } } } } },
  command(target, decision, { dir, env }) {
    const program = target.missing === true ? '/var/tmp/ksdiff/no-such-program' : '/bin/sh';
    const file = (name) => `${dir}/${name}`;
    return {
      program,
      args: ['-c', 'cat "$1"; cat "$2" >&2; exit "$3"', 'sh', file('out'), file('err'), String(Number(target.code) || 0)],
      options: { env: { PATH: env.PATH } },
    };
  },
  state: async (target) => (target.gone === true ? 'down' : 'up'),
};

export const fakeb = {
  ...common,
  key: 'fakeb', word: 'fakeb', label: 'fkb', noun: 'brokered target', brokered: true,
  tool: { name: 'fakeb_exec', nameKey: 'target', detailKey: 'command', definition: { name: 'fakeb_exec', inputSchema: { type: 'object', properties: { target: { type: 'string' } } } } },
  listFields: (target) => (target.extra === undefined ? {} : { extra: target.extra }),
  hiddenForms: (target) => list(target.forms),
  hiddenNow: (opened) => list(opened.extras.now),
  shownSecrets: (target) => list(target.shown),
  refusedReason: (opened) => opened.extras.refused ?? null,
  // What the object that perform got says, so that a comparison sees which one it was.
  perform: async (target, decision, { opened }) => ({
    ...opened.extras.result, stdout: `${opened.extras.result.stdout}${typeof target.mark === 'string' ? target.mark : ''}`,
  }),
};
