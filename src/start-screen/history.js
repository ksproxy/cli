import { DATED_FORMAT, makeLogPrinter } from '../log-format.js';
import { bare, rowsBefore } from '../log-read.js';
import { withProject } from '../paths.js';

// The earlier rows that the key h of the screen of start --interactive puts above the rows of this run: the lines of the
// log files of the projects that the screen runs, read and written as ksproxy log does it, in the columns of start with
// the date before the time. An OPENING row is without its text, which says where the target leads (bare). A log that is missing, empty or unreadable gives no row.

export const HISTORY_ROWS = 500;
// The screen cuts a row at its own width.
const WHOLE = 100000;

// projects are what start registered, { project, ruleText } each; before is when this start began. Gives the newest
// HISTORY_ROWS rows of all of them, merged by time, oldest first: { id, line, entry, project, earlier }.
export function earlierRows({
  env, projects, before, several, verbose, color,
}) {
  const found = projects.flatMap(({ project, ruleText }) => {
    const printer = makeLogPrinter({
      format: DATED_FORMAT, project, several, verbose, ruleText,
    });
    return rowsBefore(withProject(env, project), before, HISTORY_ROWS, printer).map(({ entry }) => ({ entry: bare(entry), project, printer }));
  });
  const rows = found.sort((a, b) => Date.parse(a.entry.ts) - Date.parse(b.entry.ts)).slice(-HISTORY_ROWS);
  const names = rows.map(({ entry, project }) => ({ project, target: entry.target }));
  for (const { printer } of rows) printer.setNames(names);
  return rows.map(({ entry, project, printer }, i) => ({
    id: `earlier ${i}`, line: printer.line(entry, { width: WHOLE, color }), entry, project, earlier: true,
  }));
}
