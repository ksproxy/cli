import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';

// Runs a module script in a child Node started by bash, so that the arguments can hold process substitutions, <(...),
// which give the child a pipe at /dev/fd/N, as a shell gives it to ksproxy. words is the bash text of the arguments after
// the script, such as '<(printf %s "$CERT")'; before is bash text run first in the same shell, such as an exec that opens
// a file descriptor; env holds the texts that words and before name. The script reads its arguments from
// process.argv.slice(1) and prints its answer. The child is killed after 10 seconds, so a read that waits fails the test
// and never hangs it. Gives the child's stdout, trimmed.
export function inBash(script, words, { before = '', env = {} } = {}) {
  const line = `${before}${before === '' ? '' : '; '}"$0" --input-type=module -e "$1" ${words}`;
  const child = spawnSync('bash', ['-c', line, process.execPath, script], {
    encoding: 'utf8', timeout: 10000, env: { ...process.env, ...env },
  });
  assert.equal(child.signal, null, `the child did not end: ${words}`);
  assert.equal(child.stderr, '', `the child wrote to stderr: ${words}`);
  return child.stdout.trim();
}

// The text of an import of a source module, for a script of inBash.
export const importOf = (names, file) => `import { ${names.join(', ')} } from ${JSON.stringify(new URL(`../src/${file}`, import.meta.url).href)};`;
