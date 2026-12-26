import { secretNameOf } from '../../secrets/credentials.js';
import { refusedText } from './login-texts.js';

// A login with a saved password (passwordEnv) for each ssh that ksproxy opens with one: an ssh target, the shared
// connection to the first server of a service tunnel, and the tunnel of a cluster. Apart from start.js, so that the
// tunnels (src/kinds/engines/tunnel.js) and the clusters can use it; it imports only the texts.
// A way is what a login goes to: { name, host, options, passwordEnv }, name being what the lines and the questions say
// (the target, or the tunnel of a target), never the host. loginMemory of src/start/start.js knows a server by the other three.

// The line that tells how to replace a secret that a server refused, by where its value came from: the store (a
// stored or a typed value), the variable, or the command of the inventory. Never the value.
export function wayOutOf(ref, from) {
  if (from === 'file') return 'the password came from its file in "credentials": change the file and start again';
  if (from === 'bash') return 'the password came from its bash source in "credentials": change what it gives and start again';
  // A reference of credentials names its variable or secret after its first word.
  const name = secretNameOf(ref);
  if (from === 'env') return `${name} came from the variable ${name}: change it and start again`;
  if (from === 'command') return `${name} came from its command in "secrets": change what the command gives and start again`;
  return `to replace ${name}, run: ksproxy secrets set ${name}`;
}

// Whether the error of a failed login is one of the two texts that say the server may have refused the value it got: the
// second password question, or an ssh that ended after it got it. Any other text (a question that was not answered, no
// terminal, a helper without an answer) says nothing of the value.
export function refusedByServer(error, name) {
  return error === refusedText(name) || (error.startsWith('ssh exited with code ') && error.endsWith(` after it got ${name}; if the server refused it, replace it`));
}

// The error of an open that tried the key alone, as the value was not found: its own error and why the value was not given.
export const keyAloneText = (error, missing) => `${error}; the key alone was tried: ${missing}`;

// The text of a login that got its value and never needed it: a key was enough.
export const notNeeded = (name) => `${name} was not needed: ssh logged in without it`;

// One login of way with value through askpass (the helper of the run: { login, other, memory }), around open(login),
// which runs openMaster with that login and gives its result. At a reconnect (reconnect true) there is no terminal: any
// other question ends the login. A login that cannot be made (the helper is closed, a value ssh cannot take) fails with
// its text before anything runs. A login that got the value and opened marks its server as right; one that got it and
// failed with a text of refusedByServer, not at a stop (signal), marks it as refused and gains gaveSecret, the name, so
// that the caller can say how to replace it. A login that opened without the question gains unusedSecrets: [name], as
// that value was never tried and is not remembered.
export async function savedPasswordLogin({
  askpass, way, value, reconnect = false, signal,
}, open) {
  let login;
  try {
    login = askpass.login({ target: way.name, password: { name: way.passwordEnv, value }, other: reconnect ? null : askpass.other });
  } catch (err) {
    return { ok: false, error: err.message };
  }
  const r = await open(login);
  const gave = r.password.given;
  if (gave && r.ok) askpass.memory.worked(way);
  if (gave && !r.ok && signal?.aborted !== true && refusedByServer(r.error, way.passwordEnv)) {
    askpass.memory.failed(way);
    return { ...r, gaveSecret: way.passwordEnv };
  }
  return r.ok && !r.password.asked ? { ...r, unusedSecrets: [way.passwordEnv] } : r;
}

// The same for a connection that start does not open as a target (the first server of a service tunnel or of a port
// forward, the tunnel of a cluster of the port forwards): first the memory of the run (a server that refused the value, or an ssh too old), then
// the value, lookup(name) giving { value, from } or { error }, which is the failure as it is; a stop by then (signal)
// opens nothing, nor does one that stopped() tells. The result gains from, where the value came from, for wayOutOf.
// withoutValue, when given (a connection with an identityFile), opens without the value when none was found, at a
// reconnect or when the lookup could not ask (unasked): it gets the error of the lookup and gives the result.
export async function lookedUpLogin({
  askpass, way, lookup, reconnect = false, signal, stopped = () => false, withoutValue,
}, open) {
  const problem = askpass.memory.problem(way, { reconnect });
  if (problem !== null) return { ok: false, error: problem };
  const got = await lookup(way.passwordEnv);
  const keyAlone = got.error !== undefined && withoutValue !== undefined && (reconnect || got.unasked === true);
  if (got.error !== undefined && !keyAlone) return { ok: false, error: got.error };
  if (signal?.aborted || stopped()) return { ok: false, error: 'stopped' };
  if (keyAlone) return withoutValue(got.error);
  const r = await savedPasswordLogin({
    askpass, way, value: got.value, reconnect, signal,
  }, open);
  return { ...r, from: got.from };
}
