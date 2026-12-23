// What `decideLocal` of Node answers on this machine for the other spelling of a path on a Mac's data volume.
// Run it from the folder rust: node crates/local/tests/cases/data-volume.mjs
import fs from 'node:fs';
import localKind from '../../../../../src/kinds/local/index.js';

const DATA = '/System/Volumes/Data';
const made = fs.mkdtempSync('/tmp/ksp-data-');
const real = fs.realpathSync(made);
fs.mkdirSync(`${made}/work`);
fs.writeFileSync(`${made}/work/a.txt`, 'a\n');
const env = { KSPROXY_STATE_DIR: `${made}/st`, KSPROXY_CONFIG_DIR: `${made}/cfg` };
const folders = [
  `${made}/work`, `${real}/work`, `${DATA}${real}/work`, `${DATA}${made}/work`, `${DATA}/tmp/ksp-data-not-there/work`,
];
console.log(`/tmp is ${fs.lstatSync('/tmp').isSymbolicLink() ? 'a link' : 'a folder'}; ${DATA}/tmp ${fs.existsSync(`${DATA}/tmp`) ? 'is there' : 'is not there'}`);
for (const cwd of folders) {
  for (const command of ['cat a.txt', 'cat ./missing.txt']) {
    const d = localKind.decide({ name: 'a', cwd, allow: ['cat *'] }, command, env, 'darwin');
    console.log(`${cwd.replace(/ksp-data-\w{6}/, 'N')} | ${command} | ${d.allowed ? 'allowed' : d.short}`);
  }
}
fs.rmSync(made, { recursive: true, force: true });
