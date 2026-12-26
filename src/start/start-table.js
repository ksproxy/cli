import { PORT_KIND, logFields, sanitizeForTerminal } from '../log/audit.js';
import { fitName, placesOf, render } from '../log/log-format.js';
import { PROJECT_DEFAULT } from '../inventory/paths.js';
import { sayText } from '../texts/say.js';

// The table of the opening part of ksproxy start, in the default format: a header, one row for each line of a target
// while the targets open, and a summary. The look of these lines is all here; the log lines before and after it are
// those of src/log/log-format.js.

const HEADER = {
  kind: sayText('headerKind'),
  status: sayText('headerStatus'),
  name: sayText('headerName'),
  description: sayText('headerDescription'),
  last: sayText('headerAllowed'),
};
// Every status that a row can have, for the width of its column: it is known before the first target opens.
const STATUSES = ['OPENING', 'UP', 'WARN', 'SKIPPED', 'REVIEW'];
const MAX_NAME = 40;
const MAX_DESCRIPTION = 40;
const GAP = '  ';
// The rows that show the description of their target; WARN and REVIEW give their text in the last column only.
const WITH_DESCRIPTION = new Set(['target_opening', 'target_up', 'target_skipped']);

// The places of a text on a terminal, by placesOf: 0, 1 or 2 for each sign.
function placesIn(text) {
  let places = 0;
  for (const sign of text) places += placesOf(sign);
  return places;
}

// The text cut to max places with an ellipsis at its end, which takes one place; a text that fits stays whole.
function cutPlaces(text, max) {
  if (placesIn(text) <= max) return text;
  let kept = '';
  let places = 0;
  for (const sign of text) {
    if (places + placesOf(sign) > max - 1) break;
    kept += sign;
    places += placesOf(sign);
  }
  return `${kept}…`;
}

// The text with spaces after it up to width places.
function padPlaces(text, width) {
  return text + ' '.repeat(Math.max(0, width - placesIn(text)));
}

// The text of the name column of a target: PROJECT/TARGET with several projects, the target alone with one.
const nameOf = (project, target, several) => (several ? `${project ?? PROJECT_DEFAULT}/${target}` : target);

// A description as the table and the picker of ksproxy start show it: cleaned for the terminal and cut to
// MAX_DESCRIPTION places; '' without one.
export const shownDescription = (description) => (typeof description === 'string' ? cutPlaces(sanitizeForTerminal(description), MAX_DESCRIPTION) : '');

// The shown description of a target or of a line.
const descriptionOf = (item) => shownDescription(item.description);

// The widths of the columns: each at least its header, the kind and the name and the description as long as the
// longest of the chosen targets, the name and the description at most 40. withDescription is false when no target
// has a description: the column is then left out.
function widthsOf(targets, several) {
  const descriptions = targets.map(descriptionOf);
  const longest = (texts) => texts.reduce((most, text) => Math.max(most, placesIn(text)), 0);
  return {
    kind: Math.max(HEADER.kind.length, longest(targets.map((item) => sanitizeForTerminal(item.kind)))),
    status: Math.max(HEADER.status.length, longest(STATUSES)),
    name: Math.min(Math.max(HEADER.name.length, longest(targets.map((item) => nameOf(item.project, item.target, several)))), MAX_NAME),
    description: Math.max(HEADER.description.length, longest(descriptions)),
    withDescription: descriptions.some((text) => text !== ''),
  };
}

// The pieces of a line of the table, as render of src/log/log-format.js takes them: each column padded and followed by the
// gap, the status marked so that it can be coloured, the last column never padded.
function piecesOf(widths, {
  kind, status, name, description, last,
}) {
  const pieces = [
    { text: padPlaces(kind, widths.kind) + GAP },
    { text: status, status: true },
    { text: ' '.repeat(widths.status - status.length) + GAP },
    { text: padPlaces(name, widths.name) + GAP },
  ];
  if (widths.withDescription) pieces.push({ text: padPlaces(description, widths.description) + GAP });
  pieces.push({ text: last });
  return pieces;
}

// The table of one run: targets are the chosen targets of every project, { project, target, kind, description }, kind
// the label of the kind and project null for the default; projects are the projects that each finish once; several
// says that the run has several projects.
// header({ width }) gives the header the first time, else null, and null once the table was closed. row(entry, { project,
// width, color }) gives the row of a lifecycle entry of a target, cut at width and coloured as a log line, and counts it
// for the summary (stateOf). The last column of an UP row is the count of its entry: what a target allows, or the local
// address of a port of the owner (kind fwd). said({ kind, target, text }, { project, width }) gives a line that a target
// says: an empty status, the text where the description begins, cut at width when one is given (a line that repeats the
// output of another program), else never cut. finish(project, write) waits until every project finished, or the
// table was closed: the project that finishes last writes the summary of the rows through write when a target is open
// (up or with a warning), an empty line before and after it. close() ends the table without a summary and frees every
// wait. running is true from the header until the end.
export function makeStartTable({ targets, projects, several = false }) {
  const widths = widthsOf(targets, several);
  const descriptions = new Map(targets.map((item) => [nameOf(item.project, item.target, several), descriptionOf(item)]));
  const left = new Set(projects);
  // The state of each target, and of each port of the owner, that has a row, by project and name: what the summary
  // counts. A name is used once in a project, also among the ports.
  const states = { targets: new Map(), ports: new Map() };
  let started = false;
  let ended = false;
  let release;
  const done = new Promise((resolve) => { release = resolve; });
  const end = () => {
    ended = true;
    release();
  };
  const fields = (entry, project) => logFields(entry, { project, several });
  return {
    get running() {
      return started && !ended;
    },
    header({ width } = {}) {
      if (started || ended) return null;
      started = true;
      return render(piecesOf(widths, { ...HEADER, last: HEADER.last }), width ?? Infinity, false);
    },
    row(entry, { project = null, width, color = false } = {}) {
      const key = JSON.stringify([project, entry.target]);
      const own = entry.kind === PORT_KIND ? states.ports : states.targets;
      const state = stateOf(entry.event, own.get(key));
      if (state !== undefined) own.set(key, state);
      const got = fields(entry, project);
      const name = fitName(got, widths.name);
      const description = WITH_DESCRIPTION.has(entry.event) ? descriptions.get(got.name) ?? '' : '';
      let last = got.command;
      if (entry.event === 'target_up') last = sanitizeForTerminal(entry.count ?? '');
      if (entry.event === 'target_opening') last = '';
      return render(piecesOf(widths, {
        kind: got.kind, status: got.status, name, description, last,
      }), width ?? Infinity, color);
    },
    said({ kind, target, text }, { project = null, width } = {}) {
      const got = logFields({ kind, target, text }, { project, several, said: true });
      return render(piecesOf({ ...widths, description: 0, withDescription: false }, {
        kind: got.kind, status: '', name: fitName(got, widths.name), last: got.command,
      }), width ?? Infinity, false);
    },
    async finish(project, write) {
      if (!ended && left.delete(project) && left.size === 0) {
        const all = [...states.targets.values(), ...states.ports.values()];
        if (all.some((state) => state !== 'skipped')) write(`\n${summaryText(states)}\n\n`);
        end();
      }
      await done;
    },
    close() {
      if (!ended) end();
    },
  };
}

// The state of a target after one more row of it, from its state before (undefined before its first counted row): UP
// makes it up and SKIPPED skipped, whatever came before; a WARN makes a target without a state warned, so that a target
// that opened with a warning in place of UP is counted, and a warning of a rule before UP or SKIPPED is not. OPENING
// and REVIEW change nothing.
function stateOf(event, before) {
  if (event === 'target_up') return 'up';
  if (event === 'target_skipped') return 'skipped';
  if (event === 'target_warn') return before ?? 'warned';
  return before;
}

// The part of the summary for the states of one sort, total the text of its count: N targets: U up, W with a warning, S skipped, each
// count left out when it is 0. N counts those that have a row that counts.
function partText(states, total) {
  const count = (wanted) => states.filter((state) => state === wanted).length;
  const [up, warned, skipped] = [count('up'), count('warned'), count('skipped')];
  const parts = [
    ...(up > 0 ? [sayText('summaryUp', { n: up })] : []),
    ...(warned > 0 ? [sayText('summaryWarned', { n: warned })] : []),
    ...(skipped > 0 ? [sayText('summarySkipped', { n: skipped })] : []),
  ];
  return total({ n: states.length, parts: parts.join(', ') });
}

// The summary of the table: the part of the targets, then the one of the ports of the owner, which are no targets,
// such as "3 targets: 2 up, 1 skipped; 1 port: 1 up". A sort without any is left out.
function summaryText({ targets, ports }) {
  const sorts = [
    [targets, (values) => sayText('summaryTargets', values)],
    [ports, (values) => sayText('summaryPorts', values)],
  ];
  return sorts.filter(([states]) => states.size > 0)
    .map(([states, total]) => partText([...states.values()], total)).join('; ');
}
