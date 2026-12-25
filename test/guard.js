import {
  existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync,
} from 'node:fs';
import path from 'node:path';

// Keeps every test away from the keychain and from the ksproxy folders of the owner of this machine. npm test loads this
// module in the process of every test file, with --import. temp.js and start-helpers.js import it too, for a test file
// that is run on its own without that option: a module that is loaded already does not run again.
const dir = realpathSync(mkdtempSync('/tmp/ksp-guard-'));

// No test may start the keychain program of this machine: with the home folder of a test, the security of macOS shows
// the owner a window that offers to reset the keychains. A folder with a program of each name is first in the PATH of
// this process, from which a test takes the PATH of its environments. A test that gives no stand-in of test/fixtures
// gets that program: it notes its call and fails, as a keychain that cannot be reached, and the test file fails.
const bin = path.join(dir, 'bin');
const notes = path.join(dir, 'notes');
mkdirSync(bin);
for (const name of ['security', 'secret-tool']) {
  writeFileSync(path.join(bin, name), `#!/bin/sh\necho "${name} $1" >> ${notes}\nexit 36\n`, { mode: 0o755 });
}
process.env.PATH = `${bin}${path.delimiter}${process.env.PATH}`;

// No test may use the real config and state folders: without a variable that names them they are in the home folder, so
// the home folder of this process is an empty one, and the variables that the owner may have set are gone. This holds
// for a test that gives no environment, and for one whose environment names neither folder. A test that makes one of
// them in this home folder should have named its own, and its file fails.
const home = path.join(dir, 'home');
mkdirSync(home);
process.env.HOME = home;
for (const name of ['KSPROXY_CONFIG_DIR', 'KSPROXY_STATE_DIR', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME']) delete process.env[name];

// The inventory files that tests write must pass the check of who can change them, whatever the umask of the machine is:
// a umask of 002, which some systems give each user with a group of their own, would make every file and folder that a
// test makes writable by its group.
process.umask(0o022);

// The test runner of Node sets FORCE_COLOR in its test processes when it runs in a terminal. Many tests build the
// environment of a child from this one and set NO_COLOR, and Node prints a warning on stderr for a process that has both.
delete process.env.FORCE_COLOR;

// Prints the calls of the keychain programs that were not printed yet.
let told = '';
function tell() {
  const all = existsSync(notes) ? readFileSync(notes, 'utf8') : '';
  if (all === told) return;
  console.error(`a test started a keychain program without its stand-in:\n${all.slice(told.length)}`);
  told = all;
}

// At once and not only at the end, which a file that hangs on the answer never reaches.
setInterval(tell, 200).unref();

process.on('exit', () => {
  tell();
  const made = ['.ksproxy', '.config', '.local', 'Library'].filter((name) => existsSync(path.join(home, name)));
  if (made.length > 0) console.error(`a test without its own config and state folders made this in the home folder: ${made.join(', ')}`);
  if (told !== '' || made.length > 0) process.exitCode = 1;
  rmSync(dir, { recursive: true, force: true });
});
