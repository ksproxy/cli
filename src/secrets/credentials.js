import { InventoryError, headerPlace, isObject } from '../inventory/checks.js';
import { checkSource } from './secret-sources.js';
import { sayText } from '../texts/say.js';
import { BRACES } from '../texts/values.js';

// The object credentials of an entry, the same keys in every kind, and a source object { from, key } or { from, args }
// as a value of env of a command target and of a local mcp server. Before the kind checks an entry, each key is written
// into the field that the kind reads (passwordEnv for password), with a placeholder where that field names a variable,
// so that every rule of the kind holds for the new keys too. After the check the placeholder gives way to the reference
// of the source, a text that stands wherever a variable's name stands (secrets of a target, ctx.secrets, lookup):
// "secret NAME", "env NAME", "file (KEY)", "bash (KEY)" or "user (KEY)", KEY the key of credentials that names it, such as
// password, with a number when a KEY has more than one source. A text says them as they are. A variable's name holds no
// space, so the two never meet. refs of validateInventory maps each reference to its source; src/secrets/secret-sources.js reads it.
// kubeconfig, identityFile and clientConfig are whole files: { from: "file" } gives the field its path, as the old
// field does, and every other source leaves its reference there, for src/secrets/secret-file.js to write the value to a
// private file while the connection is open. A reference never starts with "/", a path always does.

// The keys of credentials that fill one field of the entry, by kind.
const FIELD_KEYS = {
  ssh: { password: 'passwordEnv', identityFile: 'identityFile' },
  kubernetes: { kubeconfig: 'kubeconfig' },
  postgres: { uri: 'uriEnv', user: 'userEnv', password: 'passwordEnv' },
  mysql: { uri: 'uriEnv', user: 'userEnv', password: 'passwordEnv' },
  cassandra: { user: 'userEnv', password: 'passwordEnv' },
  mssql: { user: 'userEnv', password: 'passwordEnv' },
  oracle: { user: 'userEnv', password: 'passwordEnv' },
  redis: { uri: 'uriEnv', user: 'userEnv', password: 'passwordEnv' },
  mongodb: { uri: 'uriEnv' },
  elasticsearch: { user: 'userEnv', password: 'passwordEnv', apiKey: 'apiKeyEnv' },
  rabbitmq: { user: 'userEnv', password: 'passwordEnv' },
  kafka: { clientConfig: 'clientConfig' },
  mcp: { token: 'tokenEnv', user: 'userEnv' },
  reviewer: { apiKey: 'keyEnv' },
};
// The keys of credentials that make another field: auth of an http target, and the header values.
const OTHER_KEYS = { http: ['token', 'scheme', 'user', 'password', 'headers'], mcp: ['headers'] };
const FILE_KEYS = ['kubeconfig', 'identityFile', 'clientConfig'];
const TUNNEL_FIELDS = { password: 'passwordEnv', identityFile: 'identityFile' };
// What a key holds, for the refusal of a plain text in its place.
const HOLDS = {
  uri: 'connection string', password: 'password', apiKey: 'API key', token: 'token', user: 'user name',
  kubeconfig: 'kubeconfig', identityFile: 'key file', clientConfig: 'client file',
};
// The kinds whose entries may name a variable in env.
const ENV_KINDS = ['command', 'mcp'];
// The keys that are the two parts of one login, which each need a source of their own, and what a text calls a source.
const PAIRS = [['user', 'password'], ['user', 'token'], ['uri', 'password'], ['uri', 'user']];
const SOURCE_WORDS = {
  secret: 'secret', env: 'variable', file: 'file', bash: 'bash line',
};
// The old field of each part of a login that names a variable.
const OLD_PARTS = {
  user: 'userEnv', password: 'passwordEnv', uri: 'uriEnv', token: 'tokenEnv',
};
// The kinds whose user field holds a plain user name.
const PLAIN_USER_KINDS = ['postgres', 'mysql', 'cassandra', 'mssql', 'oracle'];
// The names of a target and a route that hold the name of a variable, by the field of the entry that was written.
const VALIDATED = {
  uriEnv: ['uriEnv'],
  userEnv: ['userEnv', 'basicUserEnv'],
  passwordEnv: ['passwordEnv', 'basicPasswordEnv'],
  apiKeyEnv: ['apiKeyEnv'],
  tokenEnv: ['tokenEnv'],
  bearerEnv: ['bearerEnv'],
  keyEnv: ['keyEnv'],
  basicUserEnv: ['basicUserEnv'],
  basicPasswordEnv: ['basicPasswordEnv'],
};
const MAX_USER = 256;
const PRINTABLE = /^[\x20-\x7e\u00a0-\uffff]+$/;

// The variable that a reference or a variable's name stands for, or null for a source that has none.
export function secretNameOf(ref) {
  if (!ref.includes(' ')) return ref;
  const named = /^(?:secret|env) (.+)$/.exec(ref);
  return named === null ? null : named[1];
}

// Whether a reference stands for a plain user name of credentials, which is no secret.
export const isPlainUser = (ref) => ref.startsWith('user (');

// The names under which a lookup asks for the secrets of a port forward, of the tunnel of a target and of a reviewer:
// refs finds the field of each place by them, so they are code values and are never reworded. What a person reads in
// their place is made by shownAbout.
const FORWARD_ABOUT = 'portforward ';
const TUNNEL_ABOUT = 'the tunnel of ';
const REVIEWER_ABOUT = 'the reviewer ';
export const forwardAbout = (name) => `${FORWARD_ABOUT}${name}`;
export const tunnelAbout = (name) => `${TUNNEL_ABOUT}${name}`;
export const reviewerAbout = (name) => `${REVIEWER_ABOUT}${name}`;

// A lookup name as it is printed, from the list of texts; any other name, that of a target, is printed as it is. A name of
// the inventory holds no space, so none of the three is the name of a target.
export function shownAbout(about) {
  const after = (head) => (about.startsWith(head) ? about.slice(head.length) : null);
  if (after(FORWARD_ABOUT) !== null) return sayText('portForwardLabel', { name: after(FORWARD_ABOUT) });
  if (after(TUNNEL_ABOUT) !== null) return sayText('tunnelLabel', { name: after(TUNNEL_ABOUT) });
  if (after(REVIEWER_ABOUT) !== null) return sayText('reviewerLabel', { name: after(REVIEWER_ABOUT) });
  return about;
}

// What a text calls the value of the key of credentials that stands in a field: the name of an old field as it is, else
// the key with the source, never a path or the line of bash, such as credentials.password (secret WEB1_PASSWORD).
export function shownRef(key, ref) {
  if (!ref.includes(' ')) return ref;
  return `credentials.${key} (${secretNameOf(ref) === null ? ref.slice(0, ref.indexOf(' ')) : ref})`;
}

// The references of one inventory. take gives for one entry of a kind (or for a reviewer, kind "reviewer"), at where,
// { entry, restore, rename, warnings }: entry as the kind checks it, restore(checked) puts the references into what the
// kind gave, rename(err) names the keys of credentials in a text of the kind's check in place of the fields, warnings
// lists the old fields of the entry with their new form. commands are the names that the inventory's secrets give a
// command, and about is the name that lookup gives for the entry. refs maps each reference to { source, field, fields },
// fields the field by about; files are the paths of every file source.
export function credentialRefs(commands = {}) {
  const refs = new Map();
  const files = [];
  // The reference of each source without a name, by its key and text, and how many sources each word and key has.
  const texts = new Map();
  const counts = new Map();
  let placeholders = 0;
  // The warnings for old fields, by "kind:name" of an entry.
  const warnings = new Map();
  const keep = (id, texts) => {
    if (texts.length > 0) warnings.set(id, texts);
  };

  // The reference of a source that stands in field, the same for the same source and key.
  function refOf(source, field) {
    if (source.from === 'secret' || source.from === 'env') return `${source.from} ${source.key}`;
    // The key alone, without what holds it, so that one password of a target and of its tunnel is one reference.
    const key = field.replace(/^(tunnel\.)?credentials\./, '');
    const text = JSON.stringify([key, source]);
    if (!texts.has(text)) {
      const word = `${source.from === 'plain' ? 'user' : source.from} (${key}`;
      counts.set(word, (counts.get(word) ?? 0) + 1);
      texts.set(text, `${word}${counts.get(word) === 1 ? '' : ` ${counts.get(word)}`})`);
    }
    return texts.get(text);
  }

  // whole: the value is a whole file, which no one-line question can ask for.
  function add(source, field, about, whole) {
    const ref = refOf(source, field);
    if (!refs.has(ref)) {
      refs.set(ref, { source, field, fields: new Map() });
      if (source.from === 'file') files.push(source.key);
    }
    refs.get(ref).fields.set(about, field);
    if (whole) refs.get(ref).whole = true;
    return ref;
  }

  function take(kind, raw, where, about) {
    const found = [];
    const used = [];
    const written = [];
    const entry = { ...raw };
    let touched = false;

    // The source of one key, checked, and the placeholder that the field gets for it: the variable's name of secret
    // and env, so that a rule about the name holds, else a name of no variable. A whole file stands in a field of a
    // path, so its placeholder is one.
    function place(source, field, targets, tunnel = false, whole = false) {
      // A lookup of a tunnel asks under its own name: that of a port forward is its own already (firstServerLabel of start).
      const ref = add(source, field, tunnel && !about.startsWith(FORWARD_ABOUT) ? tunnelAbout(about) : about, whole);
      // The proxy of a port forward's new cluster asks as the tunnel of that cluster, which has the name of the entry. The
      // first field of a reference stays the one of that name.
      if (kind === 'kubernetes' && about.startsWith(FORWARD_ABOUT)) {
        const { fields } = refs.get(ref);
        const cluster = tunnelAbout(about.slice(FORWARD_ABOUT.length));
        if (!fields.has(cluster)) fields.set(cluster, field);
      }
      placeholders += 1;
      let placeholder = source.from === 'secret' || source.from === 'env' ? source.key : `KSREF_${placeholders}`;
      if (whole) placeholder = `/KSREF_${placeholders}`;
      written.push({
        placeholder, ref, targets, tunnel, source, key: field.slice(field.lastIndexOf('.') + 1),
      });
      return placeholder;
    }
    const sourceAt = (value, field, holds) => checkSource(value, `${where}: ${field}`, holds);
    const both = (old, field) => {
      throw new InventoryError(sayText('valGiveOne', { where, one: old, other: field }));
    };
    const userName = (value, field) => {
      if (value.length > MAX_USER || !PRINTABLE.test(value)) {
        throw new InventoryError(sayText('valUserName', { where, field, max: MAX_USER }));
      }
      return value;
    };

    // What to write in place of an old field that names the variable name.
    const newForm = (name) => (Object.hasOwn(commands, name) ? '{ "from": "bash", "args": "..." }' : `{ "from": "secret", "key": "${name}" }`);
    const old = (field, text) => found.push(sayText('valOldField', { field, form: text }));
    const inCredentials = (key, value) => `"credentials": { "${key}": ${value} }`;
    const inTunnel = (key, value) => `"tunnel": { ${inCredentials(key, value)} }`;

    const isString = (value) => typeof value === 'string';

    // The old fields of the entry, each with the key that replaces it. A value of another type is left to the kind.
    function warnOld() {
      for (const [key, field] of Object.entries(FIELD_KEYS[kind] ?? {})) {
        const value = entry[field];
        if (value === undefined || !isString(value)) continue;
        old(field, inCredentials(key, FILE_KEYS.includes(key) ? '{ "from": "file", "key": "..." }' : newForm(value)));
      }
      if (PLAIN_USER_KINDS.includes(kind) && entry.user !== undefined) old('user', inCredentials('user', '"..."'));
      if (kind === 'http' && isObject(entry.auth)) warnAuth(entry.auth);
      // A header name is not repeated: it is a part of how the target is reached, which start never shows.
      if (OTHER_KEYS[kind]?.includes('headers') && isObject(entry.secretHeaders)) {
        const listed = Object.values(entry.secretHeaders).filter(isString).map((value, i) => `"HEADER${i + 1}": ${newForm(value)}`);
        old('secretHeaders', inCredentials('headers', `{ ${listed.join(', ')} }`));
      }
      if (isObject(entry.tunnel)) {
        if (isString(entry.tunnel.passwordEnv)) old('tunnel.passwordEnv', inTunnel('password', newForm(entry.tunnel.passwordEnv)));
        if (isString(entry.tunnel.identityFile)) old('tunnel.identityFile', inTunnel('identityFile', '{ "from": "file", "key": "..." }'));
      }
    }

    function warnAuth(auth) {
      if (isString(auth.bearerEnv)) old('auth.bearerEnv', inCredentials('token', newForm(auth.bearerEnv)));
      if (isString(auth.basicUserEnv)) old('auth.basicUserEnv', inCredentials('user', newForm(auth.basicUserEnv)));
      if (isString(auth.basicPasswordEnv)) old('auth.basicPasswordEnv', inCredentials('password', newForm(auth.basicPasswordEnv)));
      if (isString(auth.headerEnv)) old('auth.headerEnv', inCredentials('headers', `{ "HEADER": ${newForm(auth.headerEnv)} }`));
      if (isString(auth.tokenEnv)) old('auth.tokenEnv', `"credentials": { "scheme": ${JSON.stringify(auth.scheme)}, "token": ${newForm(auth.tokenEnv)} }`);
    }

    // One key that fills one field of the entry, or of its tunnel.
    function fill(holder, key, field, value, at, fields) {
      const name = `${at}credentials.${key}`;
      if (holder[field] !== undefined) both(`${at}${field}`, name);
      used.push([`${at}${field}`, name]);
      if (FILE_KEYS.includes(key)) {
        const source = sourceAt(value, name, HOLDS[key]);
        // The path as written, which the kind checks and expands as it does the old field.
        fields[field] = source.from === 'file' ? value.key : place(source, name, [field], at !== '', true);
        return;
      }
      let source;
      if (key === 'user' && typeof value === 'string' && value !== '') {
        if (PLAIN_USER_KINDS.includes(kind)) {
          if (holder.user !== undefined) both('user', name);
          fields.user = value;
          used.push(['user', name]);
          return;
        }
        source = Object.freeze({ from: 'plain', value: userName(value, name) });
      } else {
        source = sourceAt(value, name, HOLDS[key]);
      }
      if (PLAIN_USER_KINDS.includes(kind) && key === 'user' && holder.user !== undefined) both('user', name);
      fields[field] = place(source, name, VALIDATED[field], at !== '');
    }

    const objectAt = (value, name) => {
      if (!isObject(value)) throw new InventoryError(sayText('valCredentialObject', { where, field: name }));
      return value;
    };
    const keysOf = (given, allowed, name) => {
      if (Object.keys(given).some((key) => !allowed.includes(key))) {
        throw new InventoryError(sayText('valCredentialFields', { where, field: name, fields: allowed.join(', ') }));
      }
    };

    // credentials.headers: name to source, checked by the kind as secretHeaders.
    function takeHeaders(headers) {
      if (entry.secretHeaders !== undefined) both('secretHeaders', 'credentials.headers');
      used.push(['secretHeaders', 'credentials.headers']);
      if (!isObject(headers)) throw new InventoryError(sayText('valCredentialHeaders', { where, ...BRACES }));
      entry.secretHeaders = Object.fromEntries(Object.entries(headers).map(([name, value], n) => {
        const at = headerPlace('credentials.headers', name, n);
        const source = sourceAt(value, at, 'header value');
        return [name, place(source, `credentials.headers[#${n + 1}]`, [['secretHeaders', name]])];
      }));
    }

    // credentials.token (+ scheme), or credentials.user + password, of an http target, as its auth.
    function takeHttpAuth(given) {
      const {
        token, scheme, user, password,
      } = given;
      if (token === undefined && scheme === undefined && user === undefined && password === undefined) return;
      if (entry.auth !== undefined) both('auth', 'credentials.token, credentials.user or credentials.password');
      if (typeof scheme === 'string' && scheme.toLowerCase() === 'basic') {
        throw new InventoryError(sayText('valBasicScheme', { where }));
      }
      if (scheme !== undefined && token === undefined) throw new InventoryError(sayText('valSchemeNeedsToken', { where }));
      if (token !== undefined) {
        if (user !== undefined || password !== undefined) {
          throw new InventoryError(sayText('valTokenOrUser', { where }));
        }
        const source = sourceAt(token, 'credentials.token', HOLDS.token);
        if (scheme === undefined || scheme === 'Bearer') {
          entry.auth = { bearerEnv: place(source, 'credentials.token', VALIDATED.bearerEnv) };
          used.push(['auth.bearerEnv', 'credentials.token']);
        } else {
          entry.auth = { scheme, tokenEnv: place(source, 'credentials.token', VALIDATED.tokenEnv) };
          used.push(['auth.scheme', 'credentials.scheme'], ['auth.tokenEnv', 'credentials.token']);
        }
        return;
      }
      if (user === undefined || password === undefined) {
        throw new InventoryError(sayText('valCredentialsTogether', { where }));
      }
      const auth = {};
      fill(entry, 'user', 'basicUserEnv', user, '', auth);
      fill(entry, 'password', 'basicPasswordEnv', password, '', auth);
      entry.auth = auth;
    }

    function takeOwn() {
      const given = objectAt(raw.credentials, 'credentials');
      const single = FIELD_KEYS[kind] ?? {};
      keysOf(given, [...new Set([...Object.keys(single), ...(OTHER_KEYS[kind] ?? [])])], 'credentials');
      delete entry.credentials;
      for (const [key, field] of Object.entries(single)) {
        if (given[key] !== undefined) fill(entry, key, field, given[key], '', entry);
      }
      if (kind === 'http') takeHttpAuth(given);
      if (given.headers !== undefined) takeHeaders(given.headers);
    }

    // tunnel.credentials of a target or a new cluster.
    function takeTunnelKeys() {
      const { credentials, ...tunnel } = entry.tunnel;
      const given = objectAt(credentials, 'tunnel.credentials');
      keysOf(given, Object.keys(TUNNEL_FIELDS), 'tunnel.credentials');
      for (const [key, field] of Object.entries(TUNNEL_FIELDS)) {
        if (given[key] !== undefined) fill(tunnel, key, field, given[key], 'tunnel.', tunnel);
      }
      entry.tunnel = tunnel;
    }

    // env: a variable with a source object is written as fromEnv; fromEnv itself is the old field.
    function takeEnv() {
      entry.env = Object.fromEntries(Object.entries(entry.env).map(([name, value], n) => {
        if (!isObject(value)) return [name, value];
        const field = headerPlace('env', name, n);
        if (!Object.hasOwn(value, 'from')) {
          if (isString(value.fromEnv)) old(`${field}.fromEnv`, `"env": { ${JSON.stringify(name)}: ${newForm(value.fromEnv)} }`);
          return [name, value];
        }
        touched = true;
        const source = sourceAt(value, field, 'value');
        // A command target keeps the name alone under env, a local mcp server under fromEnv.
        return [name, { fromEnv: place(source, field, [['env', name], ['env', name, 'fromEnv']]) }];
      }));
    }

    warnOld();
    if (raw.credentials !== undefined && (FIELD_KEYS[kind] !== undefined || OTHER_KEYS[kind] !== undefined)) {
      touched = true;
      takeOwn();
    }
    if (isObject(entry.tunnel) && entry.tunnel.credentials !== undefined) {
      touched = true;
      takeTunnelKeys();
    }
    if (ENV_KINDS.includes(kind) && isObject(entry.env)) takeEnv();
    oneSourceEach();

    // What gives one part of the entry's own login: a source of credentials, { name, source, variable }, variable the
    // name of a secret or env source, or an old field, { name, variable }; undefined when the entry writes neither.
    function partOf(key) {
      const source = written.find((item) => !item.tunnel && item.key === key)?.source;
      if (source !== undefined) {
        return { name: `credentials.${key}`, source, variable: ['secret', 'env'].includes(source.from) ? source.key : undefined };
      }
      const field = OLD_PARTS[key];
      return typeof raw[field] === 'string' ? { name: field, variable: raw[field] } : undefined;
    }

    // Refuses one source for the two parts of one login, when at least one of them is written in credentials: two equal
    // sources, or a secret or env source with the variable of an old field. Two old fields keep the rules of their kind.
    function oneSourceEach() {
      for (const pair of PAIRS) {
        const [one, other] = pair.map(partOf);
        const [given, beside] = one?.source === undefined ? [other, one] : [one, other];
        if (given?.source === undefined || beside === undefined) continue;
        const same = beside.source === undefined
          ? beside.variable === given.variable
          : JSON.stringify(given.source) === JSON.stringify(beside.source);
        if (same) throw new InventoryError(sayText('valSameSource', {
          where, one: one.name, other: other.name, what: SOURCE_WORDS[given.source.from],
        }));
      }
    }

    // Puts the references where the kind kept the placeholders, in the objects that it gave: under the names of
    // VALIDATED, or at the one path of a header or a variable. A target and its tunnel both have a passwordEnv, and two
    // sources may share a placeholder, so each gets only its own: route is true for the route that checkTunnel gave,
    // else a tunnel is what stands under the key tunnel.
    function restore(checked, { route = false } = {}) {
      const walk = (value, path) => {
        for (const [key, item] of Object.entries(value)) {
          const at = [...path, key];
          if (isObject(item)) walk(item, at);
          const inTunnel = route || at[0] === 'tunnel';
          const found = written.find(({ placeholder, targets, tunnel }) => tunnel === inTunnel && placeholder === item && targets.some((target) => (
            Array.isArray(target) ? target.every((part, i) => at.at(i - target.length) === part) : key === target
          )));
          if (found !== undefined) value[key] = found.ref;
        }
      };
      if (written.length > 0 && checked !== null) walk(checked, []);
      return checked;
    }

    // The text of a refusal of the kind, with the keys of credentials in place of the fields that they filled.
    function rename(err) {
      if (!(err instanceof InventoryError)) return err;
      // An entry that wrote nothing for a key that it needs is told the key of credentials, not the old field.
      if (!touched) return missing(err);
      const names = { ...renamed(), ...Object.fromEntries(used) };
      const words = Object.keys(names).sort((a, b) => b.length - a.length).map((word) => word.replaceAll('.', '\\.'));
      if (words.length === 0) return err;
      // user is a word of the texts too, so it names the field only where a text starts with it.
      const pattern = new RegExp(`(?<![\\w.])(${words.map((word) => (word === 'user' ? '^user' : word)).join('|')})(?![\\w])`, 'g');
      // Every refusal of a check of an entry starts with its place.
      const head = `${where}: `;
      const text = err.message.slice(head.length);
      const named = text.replace(pattern, (word) => names[word]);
      // A key that was not given is needed, rather than a name that is not one.
      const needed = err.notAName ? /^(credentials\.[A-Za-z]+): /.exec(named) : null;
      if (needed !== null) return new InventoryError(sayText('valNeedsCredential', { where, credential: needed[1], ...BRACES }));
      return new InventoryError(sayText('valAt', { where, problem: named }));
    }

    function missing(err) {
      const found = Object.entries(FIELD_KEYS[kind] ?? {}).find(([, field]) => raw[field] === undefined
        && err.notAName && err.message.startsWith(`${where}: ${field}: `));
      return found === undefined ? err : new InventoryError(sayText('valNeedsCredential', { where, credential: `credentials.${found[0]}`, ...BRACES }));
    }

    // The fields of the kind that a refusal may name though the entry did not give them.
    function renamed() {
      return Object.fromEntries(Object.entries(FIELD_KEYS[kind] ?? {}).map(([key, field]) => [field, `credentials.${key}`]));
    }

    return {
      entry, restore, rename, warnings: found,
    };
  }

  return {
    take, keep, refs, files, warnings,
  };
}
