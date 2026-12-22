// A small npm registry on 127.0.0.1 that gives the packages of pack.mjs and nothing else: node registry.mjs DIR.
// It prints its URL and serves until it is ended. No package of another publisher is needed.
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const dir = path.resolve(process.argv[2]);
const packed = JSON.parse(fs.readFileSync(path.join(dir, 'packages.json'), 'utf8'));

const server = http.createServer((request, response) => {
  const url = `http://127.0.0.1:${server.address().port}`;
  const wanted = decodeURIComponent(new URL(request.url, url).pathname).slice(1);
  process.stderr.write(`${request.method} /${wanted}\n`);
  const tarball = packed.find((one) => wanted === `-/files/${one.file}`);
  if (tarball !== undefined) {
    response.writeHead(200, { 'content-type': 'application/octet-stream' });
    response.end(fs.readFileSync(path.join(dir, tarball.file)));
    return;
  }
  const found = packed.find((one) => one.manifest.name === wanted);
  if (found === undefined) {
    response.writeHead(404, { 'content-type': 'application/json' });
    response.end('{"error":"not found"}');
    return;
  }
  const data = fs.readFileSync(path.join(dir, found.file));
  const { version } = found.manifest;
  const dist = { tarball: `${url}/-/files/${found.file}`, integrity: `sha512-${crypto.createHash('sha512').update(data).digest('base64')}` };
  response.writeHead(200, { 'content-type': 'application/json' });
  response.end(JSON.stringify({ name: wanted, 'dist-tags': { latest: version }, versions: { [version]: { ...found.manifest, dist } } }));
});
server.listen(0, '127.0.0.1', () => console.log(`http://127.0.0.1:${server.address().port}/`));
