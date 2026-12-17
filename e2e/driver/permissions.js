// Who can change the inventory (SECURITY.md, "Inventory permissions"): a config folder that others can write is
// refused by start and by doctor, which open nothing and name the folder and its fix. The runner owns its inventory, so a
// start that works says the one WARN line (main.js checks it).
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const CONFIG = path.join(os.homedir(), '.config', 'ksproxy');
const REFUSED = 'the inventory can be changed by other users, so it is not used';

// Runs ksproxy with the arguments and env added to a small environment, with no terminal; gives { code, text }.
function run(args, env) {
  const ran = spawnSync('ksproxy', args, {
    env: {
      PATH: process.env.PATH, HOME: os.homedir(), LANG: 'C.UTF-8', ...env,
    },
    encoding: 'utf8',
    timeout: 60000,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  return { code: ran.status, text: `${ran.stdout}${ran.stderr}` };
}

// Gives the output of the refused runs, for the leak check, once the session of main.js has stopped.
export function permissionsScenario({ checks, env }) {
  checks.begin('inventory permissions');
  fs.chmodSync(CONFIG, 0o757);
  let started;
  let checked;
  try {
    started = run(['start', '--all'], env);
    checked = run(['doctor'], env);
  } finally {
    fs.chmodSync(CONFIG, 0o700);
  }
  const fix = `chmod o-w ${CONFIG}`;
  checks.check('start refuses a config folder that others can write: code 1, the folder and the fix', started.code === 1
    && started.text.includes(REFUSED) && started.text.includes(`${CONFIG}: writable by others`) && started.text.includes(fix), started.text);
  checks.check('start opens nothing then: no target line, no ready line', !/\b(OPENING|UP|READY)\b/.test(started.text), started.text);
  checks.check('doctor refuses it too: a FAIL line with the same text, code 1, no target checked', checked.code === 1
    && /\bFAIL\b/.test(checked.text) && checked.text.includes(REFUSED) && checked.text.includes(fix) && !/\bOPENING\b|\bOK\b/.test(checked.text), checked.text);
  return [started.text, checked.text];
}
