#!/usr/bin/env node
import { spawn } from 'node:child_process';

// A stand-in ssh whose server is this machine: it runs its last argument, the command for the server, with the real
// sh of this machine (sh -c COMMAND), on the same standard input, output and error, and ends with its code, 255
// after a signal. Only the check of init (its words start with -F /dev/null and end with -T -- HOST COMMAND) and a
// call (-F CONFIG -T NAME -- COMMAND) are accepted; anything else exits with 64. Used only with words that a test
// wrote.
const argv = process.argv.slice(2);
const check = argv[0] === '-F' && argv[1] === '/dev/null' && argv.at(-4) === '-T' && argv.at(-3) === '--';
const call = argv.length === 6 && argv[0] === '-F' && argv[2] === '-T' && argv[4] === '--';
if (!check && !call) {
  process.stderr.write('sh-ssh: not a check of init or a call\n');
  process.exit(64);
}
const child = spawn('sh', ['-c', argv.at(-1)], { stdio: 'inherit' });
child.on('exit', (code) => process.exit(code ?? 255));
