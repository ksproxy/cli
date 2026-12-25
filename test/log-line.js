import { DEFAULT_FORMAT, makeLogPrinter } from '../src/log/log-format.js';

// The line of an entry as start and ksproxy log print it with one project: the default format of src/log/log-format.js, the
// name column at its smallest, 10 wide. width, color and name (the text of the name column, as the checks of doctor give
// it) are given to the line, verbose to the printer. null for an entry that has no line.
export function logLine(entry, {
  width, color, verbose = false, name,
} = {}) {
  return makeLogPrinter({ format: DEFAULT_FORMAT, verbose }).line(entry, { width, color, name });
}

// The line that a target says, as start prints it with one project, in the default format.
export function saidLine(said) {
  return makeLogPrinter({ format: DEFAULT_FORMAT }).said(said);
}
