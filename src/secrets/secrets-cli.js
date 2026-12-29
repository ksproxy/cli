import { sanitizeForTerminal } from '../log/audit.js';
import { NAME_RE, checkSecretVariable, isObject } from '../inventory/checks.js';
import { PROJECT_RE } from '../inventory/paths.js';
import { SECRET_MAX_BYTES } from './secret-command.js';
import { TOKEN_TEXT } from '../kinds/mcp/browser-login.js';
import { LOGIN_LIMITS, withLoginLock } from '../kinds/mcp/login.js';
import {
  NOT_HTTP, UNUSABLE, askJson, loginUrlProblem, resourceOf,
} from '../kinds/mcp/oauth-http.js';
import { FileProblem, readLimitedFile } from '../inventory/trust.js';
import { sayText } from '../texts/say.js';

// ksproxy secrets, ksproxy secrets set NAME [VALUE], ksproxy secrets set NAME --from-file PATH and ksproxy secrets
// forget NAME: what the store remembers, for the owner's terminal only. It lists names, dates and a hint of each value (hintOf), never a token of a login and
// never more of a value than its hint. A browser login is listed as login PROJECT/TARGET and is forgotten with that
// name, after its server is told that it is over. A value is typed hidden, or it is the one word after the name on the
// command line, which is then in the shell history and in the list of running programs, or it is the content of a file
// (--from-file). Only its hint is shown, or for a file, and in the list for a value of more than one line, its size. No
// part of it is in an error text, except that a value swapped with the name, which is itself a well formed name, is
// taken for the name. An error of --from-file names the path only when a file was opened there: else a secret may
// have been given in place of the path, as --from-file "$TOKEN" does.

export const SECRETS_USAGE = sayText('usageSecrets');
export const NOTHING_REMEMBERED = sayText('secretsNothing');
export const NOTHING_CHANGED = sayText('secretsUnchanged');
export const TOO_LONG = sayText('secretTooLong');
export const NEEDS_TERMINAL = sayText('secretNeedsTerminal');
export const EMPTY_VALUE = sayText('secretEmpty');

// The shortest value whose hint shows characters of it: three of twelve are at most a quarter.
export const HINT_MIN = 12;
// A letter, number, punctuation or symbol, but not one that is drawn as nothing (the Hangul fillers, the blank braille sign).
const VISIBLE_RE = /^(?![\p{Default_Ignorable_Code_Point}\u2800])[\p{L}\p{N}\p{P}\p{S}]$/u;

// The hint of a value, for the owner's terminal: its first two characters, *** and its last one, or *** alone for a
// value of fewer than HINT_MIN characters (or one that is not a text). *** never tells the length. A character that is
// not a visible one is a ?, so that the hint cannot change the terminal. Characters are code points.
export function hintOf(value) {
  const chars = typeof value === 'string' ? Array.from(value) : [];
  if (chars.length < HINT_MIN) return '***';
  const [first, second, last] = [chars[0], chars[1], chars.at(-1)].map((char) => (VISIBLE_RE.test(char) ? char : '?'));
  return `${first}${second}***${last}`;
}

// The size of a value in bytes of UTF-8: in B below 1 KiB, else in KiB with one decimal.
export function sizeOf(value) {
  const bytes = Buffer.byteLength(value);
  return bytes < 1024 ? `${bytes} B` : sayText('secretSize', { size: (bytes / 1024).toFixed(1) });
}

// What the list shows of a value: its size when it holds a line break, as the content of a file does, else its hint.
const shownOf = (value) => (typeof value === 'string' && /[\r\n]/.test(value) ? sizeOf(value) : hintOf(value));

// The day of the time written, as toISOString gives it, in the local time of this machine: YYYY-MM-DD.
function localDay(written) {
  const at = new Date(written);
  const two = (n) => String(n).padStart(2, '0');
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
}

const NOT_READ = sayText('secretLoginNotRead');
const NO_ADDRESS = sayText('secretNoRevocation');
const LOGIN_NAME_RULE = sayText('secretLoginNameRule');

// The list line of a login: its address without query, and only when it is an http or https address: no token, no client.
function loginLine(item) {
  const url = item.value?.url;
  const where = loginUrlProblem(url) === null ? `, ${resourceOf(url)}` : '';
  return sayText('secretLoginListed', { name: item.name, where, day: localDay(item.written) });
}

// The lines of the list: each remembered login with its address, then each remembered secret by name (list sorts by
// type, then name), with its hint or size, shownOf (only when hints is true: stdout is a terminal) and the local day it was written, then the damaged files, which go to stderr and give
// exit 1. An item of another type is passed over and not counted.
async function listCommand(ctx, vault, hints) {
  const got = await vault.list();
  if (got.error) {
    ctx.err(got.error);
    return 1;
  }
  const shown = got.items.filter((item) => item.type === 'login' || item.type === 'secret');
  if (shown.length === 0) ctx.out(NOTHING_REMEMBERED);
  const secretLine = (item) => (hints
    ? sayText('secretListed', { name: item.name, shown: shownOf(item.value), day: localDay(item.written) })
    : sayText('secretListedPlain', { name: item.name, day: localDay(item.written) }));
  for (const item of shown) ctx.out(item.type === 'login' ? loginLine(item) : secretLine(item));
  for (const file of got.damaged) ctx.err(sayText('secretDamaged', { file }));
  return got.damaged.length === 0 ? 0 : 1;
}

// The write of one value and its two texts: the store's error, or remembered NAME, HINT (or what shown gives).
async function remember(name, value, ctx, vault, shown = hintOf) {
  const written = await vault.write('secret', name, value);
  if (written.error) {
    ctx.err(written.error);
    return 1;
  }
  ctx.err(sayText('secretRemembered', { name, hint: shown(value) }));
  return 0;
}

// The value of the command line as it was given, refused when it is empty or longer than 64 KiB, before the store is touched.
async function setGiven(name, value, ctx, vault) {
  const problem = value === '' ? EMPTY_VALUE : Buffer.byteLength(value) > SECRET_MAX_BYTES && TOO_LONG;
  if (problem) {
    ctx.err(problem);
    return 1;
  }
  return remember(name, value, ctx, vault);
}

// The content of the file at path, read once and kept as it is, its last line end and a byte order mark too:
// { value }, or { problem }, a text without any of the content, with unopened when nothing was opened. A link is
// followed. Only a regular file is read (readLimitedFile), so a pipe without a writer never blocks.
function contentOf(path) {
  let bytes;
  try {
    bytes = readLimitedFile(path, { maxBytes: SECRET_MAX_BYTES });
  } catch (err) {
    if (err instanceof FileProblem) return { problem: sayText('secretFileProblem', { why: err.message }) };
    return { problem: sayText('secretFileNotRead', { code: err.code }), unopened: true };
  }
  if (bytes.length === 0) return { problem: sayText('secretFileEmpty') };
  const unusable = { problem: sayText('secretFileNotText') };
  if (bytes.includes(0)) return unusable;
  try {
    return { value: new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes) };
  } catch {
    return unusable;
  }
}

// The content of a file for name, read before the store is touched. The file is never changed or removed.
async function setFromFile(name, path, ctx, vault) {
  const got = contentOf(path);
  if (got.problem !== undefined) {
    ctx.err(sayText('secretFileUnchanged', { path: got.unopened ? 'PATH' : sanitizeForTerminal(path), problem: got.problem }));
    return 1;
  }
  return remember(name, got.value, ctx, vault, sizeOf);
}

// One value for name. With no terminal nothing is touched, also when the value is given: the command is for the owner.
// The content of a file is read and written (setFromFile). A value given on the command line is written as it is
// (setGiven). Else an existing store is opened first, then the
// value is asked, hidden, inside the terminal lock, and written after the lock is let go, since the store's own unlock
// takes the lock.
async function setCommand(name, { value, path }, ctx, { terminal, vault }) {
  if (!terminal.canAsk) {
    ctx.err(NEEDS_TERMINAL);
    return 1;
  }
  if (path !== undefined) return setFromFile(name, path, ctx, vault);
  if (value !== undefined) return setGiven(name, value, ctx, vault);
  if (vault.exists()) {
    // Open the store first, so that a locked store does not throw away a typed value.
    const opened = await vault.list();
    if (opened.error) {
      ctx.err(opened.error);
      return 1;
    }
  }
  const answer = await terminal.exclusive(() => terminal.ask(sayText('secretAsk', { name })));
  if (answer.cancelled) return 1;
  if (answer.tooLong === true) {
    ctx.err(TOO_LONG);
    return 1;
  }
  if (answer.value === '') {
    ctx.err(NOTHING_CHANGED);
    return 0;
  }
  return remember(name, answer.value, ctx, vault);
}

// The removal of one remembered value. The store is never made for it.
async function forgetCommand(name, ctx, { vault }) {
  const got = await vault.remove('secret', name);
  if (got.error) {
    ctx.err(got.error);
    return 1;
  }
  if (!got.removed) {
    ctx.err(sayText('secretNotRemembered', { name }));
    return 1;
  }
  ctx.out(sayText('secretForgot', { name }));
  return 0;
}

// Tells the server of a remembered login that it is over (RFC 7009): one POST to its stored revocation address, with the
// refresh token, else the access token, and the client id. Nothing is sent to an address that is not http or https, and
// no redirect is followed. Gives null, or the reason it was not told (a text of the login's list); never a token.
async function tellServer(value, fetchImpl) {
  const { refreshToken, accessToken, clientId } = isObject(value) ? value : {};
  const usable = (text) => typeof text === 'string' && TOKEN_TEXT.test(text);
  const hasRefresh = refreshToken !== null;
  const token = hasRefresh ? refreshToken : accessToken;
  if (!usable(token) || (clientId !== undefined && typeof clientId !== 'string')) return NOT_READ;
  if (value.revocationAddress === null || value.revocationAddress === undefined) return NO_ADDRESS;
  if (loginUrlProblem(value.revocationAddress) !== null) return NOT_HTTP;
  const form = { token, token_type_hint: hasRefresh ? 'refresh_token' : 'access_token', ...(clientId === undefined ? {} : { client_id: clientId }) };
  const got = await askJson(value.revocationAddress, {
    method: 'POST', form, fetchImpl,
  });
  if (got.error !== undefined) return got.error;
  return got.status >= 200 && got.status < 300 ? null : UNUSABLE;
}

// The login read for forget: the item as read (a damaged one too), or the exit code after its text was said, for a store
// error and for a login that is not there.
async function readLogin(name, ctx, vault) {
  const got = await vault.read('login', name);
  if (got.error && got.damaged !== true) {
    ctx.err(got.error);
    return 1;
  }
  if (got.missing) {
    ctx.err(sayText('secretNotRemembered', { name }));
    return 1;
  }
  return got;
}

// The removal of one remembered login: under its lock, the login is read again, its server is told (a refusal or silence
// changes nothing), and the item goes, a damaged one too. The store is never made for it.
async function forgetLogin(name, ctx, { vault, fetchImpl, lockLimits }) {
  const first = await readLogin(name, ctx, vault);
  if (typeof first === 'number') return first;
  // The rest runs under the lock of the login when it can be taken: a renewal that is under way is waited for, and the
  // login is read again, so the server hears of the token that is current now. A lock that cannot be taken in time, or
  // a place that is not known, never keeps the owner from forgetting: the rest then runs without it.
  const rest = async () => {
    const got = await readLogin(name, ctx, vault);
    if (typeof got === 'number') return got;
    const reason = got.damaged === true ? NOT_READ : await tellServer(got.value, fetchImpl);
    if (reason !== null) ctx.err(sayText('secretServerNotTold', { reason }));
    const removed = await vault.remove('login', name);
    if (removed.error) {
      ctx.err(removed.error);
      return 1;
    }
    if (!removed.removed) {
      ctx.err(sayText('secretNotRemembered', { name }));
      return 1;
    }
    ctx.out(sayText('secretForgot', { name }));
    return 0;
  };
  const place = await vault.itemPath('login', name);
  if (place.error !== undefined) return rest();
  const done = await withLoginLock(`${place.path}.lock`, rest, { waitMs: lockLimits.lockWaitMs, staleMs: lockLimits.lockStaleMs });
  return typeof done === 'number' ? done : rest();
}

const HELP_WORDS = ['--help', '-h'];
const FROM_FILE = '--from-file';

// What the words after set NAME give: {} for no word, { value }, { path } for --from-file PATH, or null for a wrong
// form. --help or -h, as the value or as the path, asks for help. --from-file is never a value: alone, with =, before
// the name or after a value it is a mistyped form.
function setSource(name, words) {
  if (name.startsWith(FROM_FILE)) return null;
  const [first, path, ...more] = words;
  if (first === FROM_FILE) return path === undefined || path === '' || HELP_WORDS.includes(path) || more.length > 0 ? null : { path };
  if (first === undefined) return {};
  return path !== undefined || HELP_WORDS.includes(first) || first.startsWith(`${FROM_FILE}=`) ? null : { value: first };
}

// args are the words after secrets. ctx has out, err and usage(message), which prints the message and the usage text and
// gives 2. Resolves with the exit code. Set takes a name and then nothing, its value, which is not --help, -h or
// --from-file (a value typed at the question may be), or --from-file PATH (setSource); forget takes the name alone. The name is checked first, before the store
// is touched. The first word of the text of a malformed name is the
// word NAME, never the name that was given, since a mistyped value or a control sequence could stand there; the value
// is in no text but its hint after a write, except a swapped value that is a well formed name (see the top of the file).
export async function secretsCommand(args, ctx, {
  terminal, vault, fetchImpl = fetch, lockLimits = LOGIN_LIMITS, hints = false,
}) {
  const [word, name, ...more] = args;
  const form = args.length === 0 ? 'list' : (['set', 'forget'].includes(word) && name !== undefined && (word === 'set' || more.length === 0) && word);
  const source = form === 'set' ? setSource(name, more) : {};
  if (!form || source === null) return ctx.usage(SECRETS_USAGE);
  if (form === 'list') return listCommand(ctx, vault, hints);
  // One slash makes the name of a login, PROJECT/TARGET, when both parts follow their rules.
  const [project, target, ...rest] = name.split('/');
  if (form === 'forget' && rest.length === 0 && PROJECT_RE.test(project) && NAME_RE.test(target ?? '')) {
    return forgetLogin(name, ctx, { vault, fetchImpl, lockLimits });
  }
  // A word with a slash that is no login name is told as a mistyped login name.
  if (form === 'forget' && name.includes('/')) return ctx.usage(LOGIN_NAME_RULE);
  try {
    checkSecretVariable(name, 'NAME');
  } catch (err) {
    return ctx.usage(err.message);
  }
  if (form === 'forget') return forgetCommand(name, ctx, { vault });
  return setCommand(name, source, ctx, { terminal, vault });
}
