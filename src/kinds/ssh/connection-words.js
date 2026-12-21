// The text of a line that ssh wrote about a connection, without the connection: the host, the user and the port of the
// target, of every jump or proxy it uses and of every forward it makes, and any address (ssh prints the addresses it
// resolved). Used for the lines of ssh that the screen of start --interactive shows, where no connection is ever shown.

export const HOST_WORD = '[host]';
export const USER_WORD = '[user]';
export const PORT_WORD = '[port]';
export const ADDRESS_WORD = '[address]';

// Settings of -o (and of the ssh config) whose value names a connection, by lower-case key.
const SETTINGS = new Set(['hostname', 'user', 'port', 'proxyjump', 'proxycommand', 'localforward', 'remoteforward', 'dynamicforward']);
// Flags of ssh whose next word names a connection: the port, the user, the jumps and the forwards.
const FLAGS = new Set(['-p', '-l', '-J', '-L', '-R', '-D', '-W']);
// Words of a proxy command that are programs, not names.
const PROGRAMS = new Set(['ssh', 'nc', 'ncat', 'exec', 'sh', 'bash', 'netcat']);
const IPV4 = /\b\d{1,3}(?:\.\d{1,3}){3}\b/g;
const IPV6 = /(?<![\w:])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?![\w:])/gi;
const SEPARATORS = /[\s,:@=/[\]]+/;

// The words of one value that name a connection, as [text, kind] pairs: user@host:port, a list of hops, a forward.
function wordsOf(value, kind) {
  const found = [];
  for (const hop of String(value).split(',')) {
    const at = hop.lastIndexOf('@');
    if (at !== -1) {
      for (const user of hop.slice(0, at).split(SEPARATORS)) if (user !== '') found.push([user, 'user']);
    }
    for (const piece of hop.slice(at + 1).split(SEPARATORS)) {
      if (piece === '' || piece.startsWith('-') || piece.startsWith('%') || PROGRAMS.has(piece)) continue;
      found.push([piece, /^\d+$/.test(piece) ? 'port' : kind]);
    }
  }
  return found;
}

// The names in the words that give the connection: host (a word of the target, possibly user@host), extra (the arguments of
// ssh that the kind adds) and options (the -o settings of the target).
export function connectionNames({ host, extra = [], options = [] }) {
  const found = wordsOf(host, 'host');
  for (let i = 0; i < extra.length; i += 1) {
    if (FLAGS.has(extra[i]) && i + 1 < extra.length) found.push(...wordsOf(extra[i + 1], extra[i] === '-l' ? 'user' : 'host'));
  }
  for (const setting of options) {
    const match = /^\s*([A-Za-z]+)\s*[= ]\s*(.*)$/.exec(String(setting));
    if (match !== null && SETTINGS.has(match[1].toLowerCase())) found.push(...wordsOf(match[2], match[1].toLowerCase() === 'user' ? 'user' : 'host'));
  }
  return found;
}

// A function that takes the connection out of a line: each name as plain text, any case, the longest first, as a fixed
// word (HOST_WORD, USER_WORD; a port only as a whole number, PORT_WORD), then every IPv4 and IPv6 address (ADDRESS_WORD).
export function connectionMask(connection) {
  const names = connectionNames(connection);
  const words = [...new Map(names.filter(([, kind]) => kind !== 'port').map(([text, kind]) => [text.toLowerCase(), kind])).entries()]
    .sort((a, b) => b[0].length - a[0].length);
  const ports = new Set(names.filter(([, kind]) => kind === 'port').map(([text]) => text));
  return (line) => {
    let text = String(line);
    for (const [word, kind] of words) {
      const low = text.toLowerCase();
      let out = '';
      let from = 0;
      for (let at = low.indexOf(word); at !== -1; at = low.indexOf(word, from)) {
        out += text.slice(from, at) + (kind === 'user' ? USER_WORD : HOST_WORD);
        from = at + word.length;
      }
      text = out + text.slice(from);
    }
    for (const port of ports) text = text.replace(new RegExp(`(?<![\\w.])${port}(?![\\w.])`, 'g'), PORT_WORD);
    return text.replace(IPV6, ADDRESS_WORD).replace(IPV4, ADDRESS_WORD);
  };
}
