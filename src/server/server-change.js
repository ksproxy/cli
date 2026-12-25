import { shownRef } from '../secrets/credentials.js';

// The server of a target whose connection comes from a string (uriEnv), on the kinds whose server is the host and port
// of the string: postgres, mysql and redis. The string is read again at each reconnect, so it may name another server;
// a kind never sees the old string, so start keeps the server of the last open that was left open on the slot of the
// target, only in memory (never in a file, record or log), and says when a reconnect uses another one. The line names
// the variable, never a server.

// The kinds whose tunnelTo gives the one server of every string they open. mongodb has uriEnv too, but its tunnelTo
// refuses strings that it opens without a tunnel (srv, several hosts), so it gets no line.
const STRING_SERVER_KINDS = new Set(['postgres', 'mysql', 'redis']);

// The host of an address as one server is written: the host as a URL reads it (lower-cased, an IPv4 address such as
// 127.1 or 0x7f.0.0.1 as 127.0.0.1, an IPv6 address in its shortest form), without one dot at the end. A host that a URL
// does not take, such as a last label of digits that is no IPv4 address, is only lower-cased.
function oneSpelling(host) {
  let read;
  try {
    read = new URL(`http://${host}/`).hostname;
  } catch {
    read = host.toLowerCase();
  }
  return read.endsWith('.') ? read.slice(0, -1) : read;
}

// What start keeps for a target: for one with uriEnv of a kind of STRING_SERVER_KINDS the address that address()
// gives (addressOf of start, "host:port" or "[v6]:port" of the filled target from tunnelTo of the kind), its host in
// one spelling (oneSpelling), so that the same server written in other capitals, with a dot at the end or in another
// form of its IP address is the same server; else null, and address() is then not called. A refusal of the kind,
// which a target that opened does not give, keeps null, so nothing is compared.
export function serverAddressOf(kind, t, address) {
  if (t.uriEnv === undefined || !STRING_SERVER_KINDS.has(kind.key)) return null;
  const given = address().address;
  if (typeof given !== 'string') return null;
  const colon = given.lastIndexOf(':');
  return `${oneSpelling(given.slice(0, colon))}${given.slice(colon)}`;
}

// The text of the line when before and now are two known servers that differ, else null: no server kept before (a
// target skipped at start, or one without a kept server) gives no line.
export function serverMoved(t, before, now) {
  if (typeof before !== 'string' || typeof now !== 'string' || before === now) return null;
  return `now connects to another server (${shownRef('uri', t.uriEnv)} changed)`;
}
