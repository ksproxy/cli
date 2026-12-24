#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

// A stand-in for Cassandra's cqlsh: --help names --disable-history, as that one does; a call records its start in
// HOME/sql-starts.log and answers with one JSON line of its arguments and standard input.
const argv = process.argv.slice(2);
if (argv[0] === '--help') process.stdout.write('  --disable-history     Disable saving of history\n');
else {
  if (process.env.HOME) fs.appendFileSync(path.join(process.env.HOME, 'sql-starts.log'), 'cqlsh\n');
  process.stdout.write(`${JSON.stringify({ argv, stdin: fs.readFileSync(0, 'utf8') })}\n`);
}
