// Who can change the inventory (SECURITY.md, "Inventory permissions"): a config folder that the group can write is
// refused by start and by doctor, which open nothing and name the folder and its fix, and the same folder, private again,
// is accepted. The runner owns its inventory, so a start that works says the one WARN line.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const CONFIG = path.join(os.homedir(), '.config', 'ksproxy');
const REFUSED = 'the inventory can be changed by other users, so it is not used';
const CAN_CHANGE = 'you can change the inventory';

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
  fs.chmodSync(CONFIG, 0o775);
  let started;
  let checked;
  try {
    started = run(['start', '--all'], env);
    checked = run(['doctor'], env);
  } finally {
    fs.chmodSync(CONFIG, 0o700);
  }
  const fix = `chmod go-w ${CONFIG}`;
  checks.check('start refuses a config folder that the group can write: code 1, the folder and the fix', started.code === 1
    && started.text.includes(REFUSED) && started.text.includes(`${CONFIG}: writable by its group`) && started.text.includes(fix), started.text);
  checks.check('start opens nothing then: no target line, no ready line', !/\b(OPENING|UP|READY)\b/.test(started.text), started.text);
  checks.check('doctor refuses it too: a FAIL line with the same text, code 1, no target checked', checked.code === 1
    && /\bFAIL\b/.test(checked.text) && checked.text.includes(REFUSED) && checked.text.includes(fix) && !/\bOPENING\b|\bOK\b/.test(checked.text), checked.text);
  const again = run(['doctor'], env);
  checks.check('the same folder, private again, is accepted: doctor says the WARN line once and does not refuse', !again.text.includes(REFUSED)
    && again.text.split(CAN_CHANGE).length === 2, again.text);
  return [started.text, checked.text, again.text];
}
