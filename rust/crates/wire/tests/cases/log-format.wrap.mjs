// Each printer with what was asked of it, in order.
import { DATED_FORMAT, DEFAULT_FORMAT, makeLogPrinter as real } from './log-format-real.js';
import { copy, keep } from './note.js';

export * from './log-format-real.js';

export function makeLogPrinter(options) {
  const { ruleText, format, ...rest } = options;
  const note = keep({
    options: { ...copy(rest), format: copy(format) }, isDefault: format === DEFAULT_FORMAT, isDated: format === DATED_FORMAT, calls: [], rules: [],
  });
  const printer = real({
    ...options,
    ...(ruleText === undefined ? {} : {
      ruleText: (...args) => {
        const text = ruleText(...args);
        note.rules.push([copy(args), copy(text) ?? null]);
        return text;
      },
    }),
  });
  return {
    setNames(list) {
      note.calls.push(['names', copy(list)]);
      printer.setNames(list);
    },
    line(entry, how) {
      let text;
      try {
        text = printer.line(entry, how);
      } catch (err) {
        note.calls.push(['threw', copy(entry), copy(how) ?? {}]);
        throw err;
      }
      note.calls.push(['line', copy(entry), copy(how) ?? {}, text]);
      return text;
    },
    said(what, how) {
      const text = printer.said(what, how);
      note.calls.push(['said', copy(what), copy(how) ?? {}, text]);
      return text;
    },
  };
}
