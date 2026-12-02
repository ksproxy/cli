#!/usr/bin/env node
import fs from 'node:fs';

// A stand-in for a command-line client: it prints its arguments, its working folder, what that folder holds and its
// environment as one JSON line. Words among its arguments steer it: sleep, flood, fail, touch; stdin, leave and
// read-forever for its standard input; --pid-file FILE records its pid first, in one step (a rename), so that a test
// which sees the file can always read the pid. sleep, flood and read-forever never end on their own.
const argv = process.argv.slice(2);

// What standard input is: a pipe (a socket or a FIFO), a character device (/dev/null when ksproxy gives no input), or
// something else.
function stdinKind() {
  const stat = fs.fstatSync(0);
  if (stat.isFIFO() || stat.isSocket()) return 'pipe';
  return stat.isCharacterDevice() ? 'character device' : 'other';
}

const pidAt = argv.indexOf('--pid-file');
if (pidAt !== -1) {
  fs.writeFileSync(`${argv[pidAt + 1]}.part`, String(process.pid));
  fs.renameSync(`${argv[pidAt + 1]}.part`, argv[pidAt + 1]);
}

if (argv.includes('sleep')) {
  setTimeout(() => {}, 60000);
} else if (argv.includes('flood')) {
  const chunk = 'y'.repeat(65536);
  const write = () => {
    while (process.stdout.write(chunk));
    process.stdout.once('drain', write);
  };
  write();
} else if (argv.includes('fail')) {
  process.stderr.write('it failed\n');
  process.exitCode = 3;
} else if (argv.includes('stdin')) {
  // Reads standard input to its end, then prints its arguments and every byte it read.
  const kind = stdinKind();
  const chunks = [];
  process.stdin.on('data', (chunk) => chunks.push(chunk));
  process.stdin.on('end', () => {
    const bytes = Buffer.concat(chunks);
    process.stdout.write(`${JSON.stringify({
      argv, stdinKind: kind, stdinBytes: bytes.length, stdin: bytes.toString('utf8'),
    })}\n`);
  });
} else if (argv.includes('leave')) {
  // Exits at once without reading a byte of standard input.
  process.stdout.write(`stdin is a ${stdinKind()}, left unread\n`);
  process.exitCode = 4;
} else if (argv.includes('read-forever')) {
  // Reads standard input one piece at a time, slowly, and keeps running after its end.
  process.stdin.on('data', () => {
    process.stdin.pause();
    setTimeout(() => process.stdin.resume(), 100);
  });
  setInterval(() => {}, 60000);
} else {
  const report = {
    argv, cwd: process.cwd(), entries: fs.readdirSync('.'), env: process.env,
  };
  process.stdout.write(`${JSON.stringify(report)}\n`);
  if (argv.includes('touch')) fs.writeFileSync('left-behind.txt', 'x');
}
