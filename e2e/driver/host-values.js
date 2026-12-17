// The words of an inventory that the page of start --view must not show: every place where a connection can stand, in
// every target of every kind. Pure (no e2e runtime), so that test/e2e-host-values.test.js can run it on the real
// inventory.
//
// What it collects: the host alone, host:port, the user alone, and the parts of user@host, from the fields host,
// hostname, url, baseUrl, bootstrap (a list with commas too), uri, connectionString, dsn and tunnel; the fields user and
// username; the jump strings of jumps (an ssh command line such as `ssh -i KEY -o LogLevel=ERROR opsuser@app1`, or a
// bare user@host) and the ssh options of options (`ProxyJump=jumper@web1`, also HostName= and User=), walked through
// tunnels and routes at any depth. A field port is paired with the host of its object, as host:port.
// Not collected: names of variables (userEnv, passwordEnv, uriEnv ...: they are not words of the run), option names and
// flags, key and other file paths (-i KEY, UserKnownHostsFile=...), schemes, passwords, empty strings.
// A port is looked for ONLY as host:port, never as a bare number: a bare 9200 or 22 collides with counts, times and ids
// in the text of the page, and a port alone says nothing about a target.
// A word that is short or common (root, app, es ...) is NOT dropped; it stays in the list, and the caller prints the list,
// so a hit is a finding the owner sees.
// Left out: a bare word that is the name of a target or a key of the inventory (a kind): the page names those by design.
// The same host with its port is looked for all the same.
const AUTHORITY_KEYS = new Set(['host', 'hostname', 'url', 'baseUrl', 'bootstrap', 'uri', 'connectionString', 'dsn', 'tunnel']);
const USER_KEYS = new Set(['user', 'username']);
const JUMP_KEYS = new Set(['jumps', 'jump', 'proxyJump']);
const OPTION_KEYS = new Set(['options']);
// ssh flags that take a value; the value of -J and -l is a place, of -p a port, of -o an option, of the rest a path or
// a setting that is no word of a target.
const SSH_FLAGS_WITH_VALUE = new Set('BbcDEeFIiJLlmOopQRSWw'.split('').map((letter) => `-${letter}`));

// "user:pw@host:port/path", "https://host:port", "[::1]:22", "host" -> adds user, host, host:port.
function addAuthority(text, add) {
  let rest = text.trim().replace(/^[A-Za-z][A-Za-z0-9+.-]*:\/\//, '');
  rest = rest.split(/[/?#]/)[0];
  const at = rest.lastIndexOf('@');
  if (at >= 0) {
    add(rest.slice(0, at).split(':')[0]);
    rest = rest.slice(at + 1);
  }
  let first;
  for (const hop of rest.split(',')) {
    const match = /^\[([^\]]+)\](?::(\d+))?$/.exec(hop) ?? /^([^:]*)(?::(\d+))?$/.exec(hop);
    if (match !== null) {
      const [, host, port] = match;
      add(host);
      if (host !== '' && port !== undefined) add(`${host}:${port}`);
      if (first === undefined && host !== '') first = host;
    }
  }
  return first;
}

// One ssh option, "ProxyJump=jumper@web1" or "ProxyJump jumper@web1".
function addOption(text, add, ports) {
  const [, name, value] = /^\s*([A-Za-z]+)\s*[= ]\s*(.*)$/.exec(text) ?? [];
  if (name === undefined) return;
  const lower = name.toLowerCase();
  if (lower === 'proxyjump') value.split(',').forEach((hop) => addAuthority(hop, add));
  else if (lower === 'hostname') ports.host = addAuthority(value, add);
  else if (lower === 'user') add(value.trim());
  else if (lower === 'port') ports.port = value.trim();
}

// "ssh -i KEY -o LogLevel=ERROR opsuser@app1": the words of a command line of ssh, or a bare "user@host".
function addJump(text, add) {
  const tokens = text.trim().split(/\s+/).filter(Boolean);
  if (tokens[0] === 'ssh' && tokens.length > 1) tokens.shift();
  const ports = {};
  let destination;
  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i];
    if (token.startsWith('-') && token.length > 2 && SSH_FLAGS_WITH_VALUE.has(token.slice(0, 2))) {
      // -oKey=value, -Jhost, -lname, -p22 or -iKEY, the value glued to the flag.
      const [flag, value] = [token.slice(0, 2), token.slice(2)];
      if (flag === '-o') addOption(value, add, ports);
      else if (flag === '-J') value.split(',').forEach((hop) => addAuthority(hop, add));
      else if (flag === '-l') add(value);
      else if (flag === '-p') ports.port = value;
    } else if (SSH_FLAGS_WITH_VALUE.has(token)) {
      const value = tokens[i + 1] ?? '';
      i += 1;
      if (token === '-o') addOption(value, add, ports);
      else if (token === '-J') value.split(',').forEach((hop) => addAuthority(hop, add));
      else if (token === '-l') add(value);
      else if (token === '-p') ports.port = value;
    } else if (!token.startsWith('-')) {
      destination = addAuthority(token, add);
    }
  }
  const host = destination ?? ports.host;
  if (host !== undefined && ports.port !== undefined && /^\d+$/.test(ports.port)) add(`${host}:${ports.port}`);
}

export function hostValues(inventory, targetNames) {
  const found = new Set();
  const add = (word) => {
    if (typeof word === 'string' && word.trim().length > 0) found.add(word.trim());
  };
  const strings = (value) => (Array.isArray(value) ? value : [value]).filter((item) => typeof item === 'string');
  const walk = (value) => {
    if (Array.isArray(value)) {
      value.forEach(walk);
      return;
    }
    if (value === null || typeof value !== 'object') return;
    let host;
    let port;
    for (const [key, item] of Object.entries(value)) {
      if (AUTHORITY_KEYS.has(key)) {
        strings(item).forEach((text) => text.split(key === 'bootstrap' ? ',' : '\n').forEach((part) => {
          const seen = addAuthority(part, add);
          if (key === 'host' || key === 'hostname') host = seen;
        }));
      } else if (USER_KEYS.has(key)) {
        strings(item).forEach(add);
      } else if (JUMP_KEYS.has(key)) {
        strings(item).forEach((text) => addJump(text, add));
      } else if (OPTION_KEYS.has(key)) {
        const ports = {};
        strings(item).forEach((text) => (text.trim().startsWith('-') ? addJump(text, add) : addOption(text, add, ports)));
      } else if (key === 'port' && (typeof item === 'number' || typeof item === 'string')) {
        port = String(item);
      }
      walk(item);
    }
    if (host !== undefined && port !== undefined && /^\d+$/.test(port)) add(`${host}:${port}`);
  };
  walk(inventory);
  const shown = new Set([...targetNames, ...Object.keys(inventory)]);
  return [...found].filter((word) => !shown.has(word));
}
