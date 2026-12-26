import { run } from '../server/exec.js';
import { secretToolBin, securityBin } from '../inventory/paths.js';

// The keychain programs that keep the key of the store: security on macOS and secret-tool on Linux. The key, as base64
// text, reaches them on standard input only, never as an argument. Every call has a short time limit.

export const KEYCHAIN_SERVICE = 'ksproxy';
export const KEYCHAIN_MS = 10000;
// The exit code of security find-generic-password when the item is not there.
const SECURITY_MISSING = 44;

// The keychain program of this machine: security on macOS, secret-tool on Linux with a session bus, else null.
export function keychainProgram(env, platform) {
  if (platform === 'darwin') return 'security';
  if (platform === 'linux' && env.DBUS_SESSION_BUS_ADDRESS) return 'secret-tool';
  return null;
}

// The text of an output without one line end at its end.
const withoutLineEnd = (text) => (text.endsWith('\n') ? text.slice(0, -1) : text);

// Saves text as the item of account. Nothing is given back: the caller loads the item to see that it is there.
export async function keychainSave(program, account, text, { env, runner = run }) {
  if (program === 'security') {
    await runner(securityBin(env), ['-i'], {
      env, timeoutMs: KEYCHAIN_MS, input: `add-generic-password -U -s ${KEYCHAIN_SERVICE} -a ${account} -w ${text}\n`,
    });
  } else {
    await runner(secretToolBin(env), ['store', '--label=ksproxy store key', 'service', KEYCHAIN_SERVICE, 'account', account], {
      env, timeoutMs: KEYCHAIN_MS, input: text,
    });
  }
}

// The item of account: { text }, { missing: true } when the keychain answers that it is not there, or
// { unreachable: true } for any other answer. security tells a missing item by its exit code 44. secret-tool exits 1
// both when the item is not there and when it cannot reach the keychain: a missing item is an exit 1 that printed
// nothing at all, on standard output or standard error.
export async function keychainLoad(program, account, { env, runner = run }) {
  if (program === 'security') {
    const result = await runner(securityBin(env), ['find-generic-password', '-s', KEYCHAIN_SERVICE, '-a', account, '-w'], {
      env, timeoutMs: KEYCHAIN_MS,
    });
    if (result.exitCode === 0) return { text: withoutLineEnd(result.stdout) };
    if (result.exitCode === SECURITY_MISSING) return { missing: true };
    return { unreachable: true };
  }
  const result = await runner(secretToolBin(env), ['lookup', 'service', KEYCHAIN_SERVICE, 'account', account], {
    env, timeoutMs: KEYCHAIN_MS,
  });
  const text = withoutLineEnd(result.stdout);
  if (result.exitCode === 0 && text !== '') return { text };
  if (result.exitCode === 1 && result.stdout === '' && result.stderr === '') return { missing: true };
  return { unreachable: true };
}
