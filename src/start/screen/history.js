import { PORT_CLOSE_EVENT, PORT_OPEN_EVENT } from '../../log/audit.js';
import { DATED_FORMAT, makeLogPrinter } from '../../log/log-format.js';
import { bare, isCall, lastRows } from '../../log/log-read.js';
import { withProject } from '../../inventory/paths.js';
import { rowBox } from './boxes.js';

// The earlier rows that the key h of the screen of start --interactive puts above the rows of this run: the lines of the
// log files of the projects that the screen runs, written as ksproxy log writes them, in the columns of start with the
// date before the time. A log that is missing, empty or unreadable gives no row.

export const HISTORY_ROWS = 500;
// The screen cuts a row at its own width.
const WHOLE = 100000;
// The events whose text ksproxy writes in one form, with counts or with the address that it listens on. Every other line
// of a target or of CLOSING can hold any text of a program or a server, so an earlier row shows none of it, except the UP
// row of an open, which keeps its description and count (with -v, and in its box).
const KEEPS_TEXT = new Set(['session_start', 'session_end', 'session_exposed', 'session_unexposed']);
// What ksproxy portforward writes of a port: start shows no row for it.
const NO_ROW = new Set([PORT_OPEN_EVENT, PORT_CLOSE_EVENT]);

// An entry as an earlier row shows it.
function shownEntry(entry) {
  const shown = bare(entry);
  if (isCall(shown) || shown.event === 'call_start' || KEEPS_TEXT.has(shown.event)) return shown;
  const { message, ...rest } = shown;
  return rest;
}

// projects are what start registered, { project, ruleText } each; before is when this start began. Gives the newest
// HISTORY_ROWS rows of all of them, merged by time, oldest first: { id, line, entry, project, earlier }. An entry whose
// line or box cannot be made, such as one with a field of a wrong type, is left out.
export function earlierRows({
  env, projects, before, several, verbose, color,
}) {
  const found = projects.flatMap(({ project, ruleText }) => {
    const printer = makeLogPrinter({
      format: DATED_FORMAT, project, several, verbose, ruleText,
    });
    const shows = (entry) => {
      try {
        if (!(Date.parse(entry.ts) < before) || NO_ROW.has(entry.event)) return false;
        const shown = shownEntry(entry);
        const line = printer.line(shown, { width: WHOLE });
        if (line === null) return false;
        rowBox({ entry: shown, project, text: line }, { several, ruleText });
        return true;
      } catch {
        return false;
      }
    };
    return lastRows(withProject(env, project), HISTORY_ROWS, shows).map((entry) => ({ entry: shownEntry(entry), project, printer }));
  });
  const rows = found.sort((a, b) => Date.parse(a.entry.ts) - Date.parse(b.entry.ts)).slice(-HISTORY_ROWS);
  const names = rows.map(({ entry, project }) => ({ project, target: entry.target }));
  for (const { printer } of rows) printer.setNames(names);
  return rows.map(({ entry, project, printer }, i) => ({
    id: `earlier ${i}`, line: printer.line(entry, { width: WHOLE, color }), entry, project, earlier: true,
  }));
}
