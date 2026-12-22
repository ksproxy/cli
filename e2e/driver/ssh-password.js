// The saved ssh passwords (docs/kinds/ssh.md, "A saved password"), the parts that the session of main.js cannot show:
// a wrong password, in a project of its own, and the search for the three password values in every file and process of
// the runner. The two good logins, web1-pw and app1-pw (the second one behind a ProxyJump), are targets of the inventory
// (e2e/driver/inventory.js) that ssh.js calls.
//
// The servers are web1 and app1 (e2e/images/server/start.sh): the login pwuser there has a password and no key, and the
// server asks for the password method only, so a wrong value ends the login with one failure.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { lineRe } from './tunnels.js';
import { waitFor } from './lib.js';
import { pidsOf, startPlain } from './session.js';

const HOME = os.homedir();
const PROJECT = 'ssh-password';
const WRONG = 'WEB1_WRONG_PASSWORD';
// A name that main.js never gives to start: no source holds it.
const UNSET = 'WEB1_UNSET_PASSWORD';
const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The project: one login with a wrong password, and one with the right one, which must open as if nothing had failed.
export const PROJECT_INVENTORY = {
  ssh: [
    {
      name: 'web1-pw-bad',
      host: 'pwuser@web1',
      passwordEnv: WRONG,
      description: 'web1 with a wrong password',
      allow: ['uptime'],
    },
    {
      name: 'web1-pw-good',
      host: 'pwuser@web1',
      passwordEnv: 'WEB1_PASSWORD',
      description: 'web1 with the right password',
      allow: ['uptime'],
    },
    {
      // The key of the runner (its ssh configuration names the same file) and a variable that nothing sets, in a start with
      // no terminal: docs/kinds/ssh.md, "A key and no value": the key alone opens it, in batch mode, with no helper.
      name: 'web1-key-nopw',
      host: 'web1',
      identityFile: '/secrets/id_ed25519',
      passwordEnv: UNSET,
      description: 'web1 with the key, and a password variable that is not set',
      allow: ['uptime'],
    },
  ],
};

// What start says for a login that got a value and failed (src/kinds/ssh/login-texts.js), and the line that follows with
// the way out; the value came from the variable of start.
const FAILED = `ssh exited with code 255 after it got ${WRONG}; if the server refused it, replace it`;
const WAY_OUT = `${WRONG} came from the variable ${WRONG}: change it and start again`;

// Runs start --project in the background, as the owner of a server with a password who made a mistake: env holds
// WEB1_WRONG_PASSWORD, a value that no server has. Gives the terminal text, for the leak check.
export async function sshPasswordProjectScenario({ checks, env }) {
  const secretValue = env[WRONG];
  const projects = path.join(HOME, '.config', 'ksproxy', 'projects');
  fs.mkdirSync(projects, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(projects, `${PROJECT}.json`), `${JSON.stringify(PROJECT_INVENTORY, null, 2)}\n`, { mode: 0o600 });

  checks.begin('ssh: a wrong password, in a project of its own');
  const started = await startPlain(env, ['--project', PROJECT]);
  const text = started.output();
  checks.check('web1-pw-bad: SKIPPED, with the text that says the value was given and the server refused it',
    lineRe('ssh', 'web1-pw-bad', 'SKIPPED', escaped(FAILED)).test(text), text);
  checks.check('web1-pw-bad: the way out is named, and it is the variable, not a value', text.includes(WAY_OUT), text);
  checks.check('web1-pw-good: UP, the wrong value of the other login does not touch it',
    lineRe('ssh', 'web1-pw-good', 'UP').test(text), text);
  // The warning of the old field passwordEnv names the variable as the key of the new form; no other line does.
  const aboutUnset = text.split('\n').filter((line) => line.includes(UNSET) && !line.includes('passwordEnv is old; write'));
  checks.check('web1-key-nopw: UP with the key alone, and no text about the variable that is not set',
    lineRe('ssh', 'web1-key-nopw', 'UP').test(text) && aboutUnset.length === 0, text);
  const alone = pidsOf((cmd) => /^(\S*\/)?ssh\b/.test(cmd) && cmd.includes('ControlPath=') && cmd.includes('-i /secrets/id_ed25519')
    && cmd.includes('BatchMode=yes') && !cmd.includes('BatchMode=no') && !cmd.includes('NumberOfPasswordPrompts'));
  checks.check('web1-key-nopw: its ssh runs with BatchMode=yes, no password question and no helper of ksproxy', alone.length > 0, `pids: ${alone.join(', ')}`);
  // ssh writes its own lines, such as "pwuser@web1: Permission denied (password).", so only the rows of ksproxy are looked at.
  const own = text.split('\n').filter((line) => /^ssh +(SKIPPED|UP) /.test(line) || line.includes(WAY_OUT)).join('\n');
  checks.check('the rows and the way out of ksproxy name no password value and no login', !/pwuser/.test(own) && !text.includes(secretValue), own);
  const how = await started.stop();
  checks.check('SIGINT stops start', how.code === 0, JSON.stringify(how));
  const left = await waitFor(() => (sshOfStart().length === 0 ? [] : null), { ms: 10000, what: 'the ssh of start to end' }).catch(sshOfStart);
  checks.check('no shared connection ssh is left', left.length === 0, left.join('\n'));
  return text;
}

// The pids of the ssh programs of this machine that start made (its control connections): by their ControlPath.
const sshOfStart = () => pidsOf((cmd) => /^(\S*\/)?ssh\b/.test(cmd) && cmd.includes('ControlPath=')).map(String);

// The files below root that hold one of values: the paths, never the values. A folder that cannot be read, a socket or
// a link is skipped, and so is a file over 20 MiB (the seeded logs of the servers are not on this machine).
function filesWith(root, values) {
  const found = [];
  const walk = (dir) => {
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const file = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(file);
      } else if (entry.isFile()) {
        try {
          if (fs.statSync(file).size > 20 * 1024 * 1024) continue;
          const text = fs.readFileSync(file, 'utf8');
          if (values.some((value) => text.includes(value))) found.push(file);
        } catch {
          // a file that cannot be read cannot hold what this check looks for
        }
      }
    }
  };
  walk(root);
  return found;
}

// The pids of the processes of this machine whose command line, or, for an ssh, whose environment, holds one of values.
// The environment of start itself is the owner's, where the variables stand by design; the environment of an ssh is not.
function processesWith(values) {
  const found = [];
  for (const name of fs.readdirSync('/proc').filter((entry) => /^\d+$/.test(entry))) {
    try {
      const cmdline = fs.readFileSync(`/proc/${name}/cmdline`, 'utf8');
      const isSsh = /^(\S*\/)?ssh\0/.test(cmdline);
      const environ = isSsh ? fs.readFileSync(`/proc/${name}/environ`, 'utf8') : '';
      if (values.some((value) => cmdline.includes(value) || environ.includes(value))) found.push(name);
    } catch {
      // a process that ended, or that is not ours
    }
  }
  return found;
}

// The search for the values in every file that ksproxy writes or reads for a login (its state and logs, its
// configuration, the temporary folder, the ssh folder of the runner) and in the processes, with the three values of
// passwords (values: { name: value }). The run is over: start has stopped, so no ssh of it is left to be found either.
// One check for each place, none for the files of /secrets, which hold the values by design.
export function passwordFileChecks(checks, values) {
  checks.begin('ssh: the saved passwords are in no file and no command line');
  const list = Object.values(values);
  const places = {
    'the state and logs of ksproxy': path.join(HOME, '.ksproxy'),
    'the configuration of ksproxy': path.join(HOME, '.config', 'ksproxy'),
    'the temporary folder': os.tmpdir(),
    'the ssh folder of the runner': path.join(HOME, '.ssh'),
  };
  for (const [place, root] of Object.entries(places)) {
    const found = filesWith(root, list);
    checks.check(`${place}: no password of a login`, found.length === 0, `found in: ${found.join(', ')}`);
  }
  const pids = processesWith(list);
  checks.check('no process holds a password of a login in its command line, nor in the environment of an ssh', pids.length === 0, `pids: ${pids.join(', ')}`);
}
