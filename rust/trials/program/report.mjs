// Prints each result file of install-test.mjs as one notice of GitHub, so that the REST API can read it.
// node report.mjs FILE...
import fs from 'node:fs';
import path from 'node:path';

for (const file of process.argv.slice(2)) {
  const lines = JSON.parse(fs.readFileSync(file, 'utf8')).map((one) => JSON.stringify(one));
  console.log(`::notice title=${path.basename(file, '.json')}::${lines.join('\n').replaceAll('%', '%25').replaceAll('\n', '%0A')}`);
}
