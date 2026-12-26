import { logFields, ruleShown, sanitizeForTerminal } from '../../log/audit.js';
import { idOf } from '../../log/log-format.js';
import { fieldsOf, rulesOf } from '../../web/fields.js';

// The text of the boxes of the screen of ksproxy start --interactive, as lines { title, lines }: the box of a row of the
// log (v in the log), the box of a target (v in the table) and the box of the key ?. Every text is cleaned here. A box shows never the answer of
// a call (the log does not keep it), never a connection and never a secret.

const clean = (text) => sanitizeForTerminal(String(text ?? ''));
const bytes = (value) => (Number.isFinite(value) ? `${value}B` : null);

// "name: value" lines, empty values left out.
const field = (name, value) => (value === null || value === undefined || value === '' ? [] : [`${name}: ${clean(value)}`]);

// The events of a line that says UP or DOWN: start ends it after that word without -v, so the box says the rest.
const STATE_EVENTS = new Set(['target_up', 'target_recovered', 'target_down']);

// The box of a row: its id (the first characters of its callId, blank for a row that is no call), time, kind and name as the title; for a call its status (word, exit code, duration), command,
// rule, review reason, refusal reason and sizes; for any other row its whole text, and for a row of an UP or DOWN line the
// reason, the text that -v prints behind the word, when the row does not end with it. A STARTED row shows what it has so far.
export function rowBox(row, { several = false, ruleText } = {}) {
  const source = row.entry ?? (row.said === undefined ? null : row.said);
  const fields = source === null ? null : logFields(source, {
    project: row.project, several, plain: true, said: row.entry === undefined, ruleText,
  });
  // An earlier row of the key h says its date, as its line does.
  const when = row.earlier === true ? `${fields?.date} ${fields?.time}` : fields?.time;
  const title = fields === null ? 'row' : `${idOf(row.entry)}  ${when}  ${fields.kind}  ${fields.name}`.trim();
  const entry = row.entry;
  const isCall = entry !== undefined && (entry.event === undefined || entry.event === 'call' || entry.event === 'call_start');
  if (!isCall) {
    const text = clean(row.text).trim();
    // A row of start -v ends with the reason, unless it was cut.
    const reason = entry !== undefined && STATE_EVENTS.has(entry.event) && !text.endsWith(clean(fields.command).trim()) ? fields.command : '';
    return { title, lines: [text, ...field('reason', reason)] };
  }
  const exit = entry.event === 'call_start' || entry.exitCode === undefined || entry.exitCode === null || fields.status.startsWith('exit ') ? null : `exit ${clean(entry.exitCode)}`;
  const status = [fields.status, exit, fields.duration === '' ? null : fields.duration].filter((part) => part !== null && part !== '').join(', ');
  const review = entry.review !== null && typeof entry.review === 'object' ? clean(entry.review.reason ?? 'model approved') : null;
  const sizes = [bytes(entry.stdoutBytes) && `out ${bytes(entry.stdoutBytes)}`, bytes(entry.stderrBytes) && `err ${bytes(entry.stderrBytes)}`].filter(Boolean).join(', ');
  const rule = ruleShown(entry, ruleText);
  return {
    title,
    lines: [
      ...field('status', status),
      ...field('command', fields.command),
      ...field('rule', rule),
      ...field('review', review),
      ...field('reason', entry.decision === 'refused' ? entry.reason : null),
      ...field('size', sizes),
    ],
  };
}

// The box of a target of the table: its status and the reason of it, the description, what it allows, the fields that the
// web page shows for it, and its allow and block rules as texts. item is { kind, target, raw } or null for a target that
// is not known any more.
export function targetBox(target, item) {
  const lines = [
    ...field('status', target.status ?? 'not opened'),
    ...field('reason', target.reason),
    ...field('description', target.description),
    ...field('allowed', target.count),
  ];
  if (item !== null) {
    for (const { name, value } of fieldsOf({ ...item, forward: undefined })) {
      if (name !== 'description') lines.push(...field(name, value));
    }
    const rules = rulesOf({ ...item, forward: undefined });
    if (rules !== null) {
      lines.push('', 'allow:', ...rules.allow.map((rule) => `  ${clean(rule)}`));
      lines.push('block:', ...(rules.block.length === 0 ? ['  none'] : rules.block.map((rule) => `  ${clean(rule)}`)));
    }
  }
  return { title: `${clean(target.kind)}  ${clean(target.name)}`, lines };
}

// The box of the key ?: the keys that the keys bar does not name, a line for each, in the order of `lines`. keys are those
// of its lines: the box does what they do from the screen. reconnect says that a target of the table is selected, secret
// that it waits for a secret that can be typed.
export function moreBox({ reconnect, secret }) {
  const shown = [
    ['h', 'history', 'earlier runs'],
    ['a', 'agent', 'connect an agent'],
    ...(reconnect ? [['r', 'reconnect', 'the selected target']] : []),
    ...(secret ? [['s', 'secret', 'type the missing secret']] : []),
  ];
  return {
    title: 'more',
    keys: shown.map(([key]) => key),
    lines: shown.map(([key, name, what]) => `${key}  ${name.padEnd(11)}${what}`),
  };
}
