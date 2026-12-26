import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import sea from 'node:sea';
import { fileURLToPath } from 'node:url';
import { startPage } from './server.js';
import { makeState } from './state.js';
import { lineSplitter, parseLine } from './process.js';
import { makeTestAsker } from './tester-route.js';
import { IN_PROGRAM } from '../cli/self.js';

// The code that runs inside the page process of ksproxy start --view (src/web/main.js calls runPage). It reads the lines
// that start sends on standard input, starts the page server with a new key, and writes its address once on standard
// output. When start ends, also by kill -9, its end of the pipe closes, and the page ends at once.

// The fixed files of the page, read once at the start.
export const PAGE_DIR = fileURLToPath(new URL('./page/', import.meta.url));
export const ASSET_PREFIX = 'page/';
export const PAGE_TYPES = Object.freeze({
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.svg': 'image/svg+xml',
});
// Served while the folder of the page does not exist yet.
const PLACEHOLDER = { 'index.html': { type: PAGE_TYPES['.html'], body: '<!doctype html>\n<title>ksproxy</title>\n' } };

// The one file of the folder vendor/ that the page serves: the style sheet of Pico CSS, under that same path.
export const VENDOR_FILE = 'vendor/pico.min.css';

// The files of the page folder that have a type of PAGE_TYPES, by name, and VENDOR_FILE when it is there (nothing else of
// vendor/ is served); the placeholder when there is no folder.
export function pageFiles(dir = PAGE_DIR) {
  if (!fs.existsSync(dir)) return PLACEHOLDER;
  const files = {};
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const type = PAGE_TYPES[path.extname(entry.name)];
    if (entry.isFile() && type !== undefined) {
      files[entry.name] = { type, body: fs.readFileSync(path.join(dir, entry.name)) };
    }
  }
  const vendor = path.join(dir, ...VENDOR_FILE.split('/'));
  if (fs.existsSync(vendor)) files[VENDOR_FILE] = { type: PAGE_TYPES['.css'], body: fs.readFileSync(vendor) };
  return files;
}

// The page files of a program file, from its assets page/NAME, which scripts/build-binary.mjs writes from pageFiles.
export function assetFiles(assets = sea) {
  const files = {};
  for (const key of assets.getAssetKeys()) {
    if (!key.startsWith(ASSET_PREFIX)) continue;
    const name = key.slice(ASSET_PREFIX.length);
    files[name] = { type: PAGE_TYPES[path.extname(name)], body: Buffer.from(assets.getAsset(key)) };
  }
  return files;
}

// The files that the page serves: of the folder, or inside a program file of the program.
export function ownPageFiles(inProgram = IN_PROGRAM, assets = sea) {
  return inProgram ? assetFiles(assets) : pageFiles();
}

// Runs the page in proc ({ env, stdin, stdout, exit }). Each line from start goes to state.told, but an answer of a rule
// test, {tested}, which goes to the asker of the test (src/web/tester-route.js); the asker writes its tests to start on
// standard output, after the address. The end or an error of standard input, or an error of standard output, ends the
// process at once with code 0. A server that cannot start ends it with code 1, and start then sees no address.
export async function runPage(proc, {
  make = makeState, start = startPage, files = ownPageFiles(), key = crypto.randomBytes(32).toString('hex'),
} = {}) {
  const state = make(proc.env);
  const tests = makeTestAsker({ send: (line) => proc.stdout.write(`${JSON.stringify(line)}\n`), state });
  let page = null;
  let ended = false;
  function end(code) {
    if (ended) return;
    ended = true;
    if (page !== null) page.close();
    proc.exit(code);
  }
  proc.stdout.on('error', () => end(0));
  proc.stdin.on('error', () => end(0));
  proc.stdin.on('end', () => end(0));
  proc.stdin.on('close', () => end(0));
  proc.stdin.setEncoding('utf8');
  proc.stdin.on('data', lineSplitter((text) => {
    const line = parseLine(text);
    if (line === null) return;
    if (Object.hasOwn(line, 'tested')) {
      tests.answer(line.tested);
      return;
    }
    try {
      state.told(line);
    } catch {
      // a line the state cannot take is dropped
    }
  }));
  let opened;
  try {
    opened = await start({
      key, files, state, ask: tests.ask,
    });
  } catch {
    end(1);
    return;
  }
  if (ended) {
    opened.close();
    return;
  }
  page = opened;
  proc.stdout.write(`${JSON.stringify({ ready: { port: page.port, key } })}\n`);
}
