import { readAuditEntries } from '../src/log/audit.js';

// Helpers for the checks of the opening part of ksproxy start: the rows of its table, and the connection of a target,
// which the screen no longer shows and the audit log keeps.

// A pattern of one row of the table: the kind, the status and the name, apart by spaces, then rest, a pattern of what
// follows the name (the description and the last column, or the text of a said line, whose status is ''), up to the
// end of its line. Without rest the row ends after the name. kind, status and name are taken as they are written.
export function rowRe(kind, status, name, rest = '') {
  const plain = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const head = status === '' ? `${plain(kind)} +${plain(name)}` : `${plain(kind)} +${plain(status)} +${plain(name)}`;
  return new RegExp(`(?:^|\\n)${head}${rest === '' ? '' : ` +${rest}`}\\n`);
}

// The messages of the target_opening entries of a target in the audit log at file, in order: the connection.
export function openingsOf(file, target) {
  return readAuditEntries(file)
    .map(({ entry }) => entry)
    .filter((entry) => entry.event === 'target_opening' && entry.target === target)
    .map((entry) => entry.message);
}

// The limits of a start whose test checks that a fast open shows no OPENING row: an open may take this long, far more
// than any test, before its OPENING row is shown, so that a slow or busy machine never shows one.
export const NO_LATE_OPENING = Object.freeze({ openingMs: 10 * 60 * 1000 });
