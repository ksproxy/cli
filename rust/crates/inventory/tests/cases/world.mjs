// The config and state folders of several projects, with their inventory files and live sessions, and what Node says
// that the files of the other projects keep from a command: ports, secret files, credential variables.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { mutations, RICH } from './mutate.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '../../../../../src');
const projects = await import(path.join(src, 'projects.js'));
const inventory = await import(path.join(src, 'inventory.js'));
const { KINDS } = await import(path.join(src, 'kinds/index.js'));
const { withProject, sessionDir } = await import(path.join(src, 'paths.js'));

const PORTS = [3000, 3001, 8001, 8002, 15432, 16443, 16444, 16445, 18080, 27017];
const ODD_PORTS = ['3000', null, 1.5, -1, 0, 1e300, true, [3000]];

export function worlds(valid, seed) {
  let state = (seed % 2147483646) + 1;
  const next = (n) => {
    state = (state * 48271) % 2147483647;
    return state % n;
  };
  const pick = (list) => list[next(list.length)];
  const changed = mutations(valid, seed + 7);
  const port = () => (next(4) === 0 ? pick(ODD_PORTS) : pick(PORTS));
  const bases = [...RICH, ...valid];

  // Files that are no valid inventory and still name ports and files.
  const partial = () => {
    const entry = () => pick([
      null, 'x', {}, { proxyPort: port() }, { tunnel: { localPort: port() } }, { tunnel: 'x' },
      { kubeconfig: pick(['/k/a', '~/k/b', 'rel', '', 5, '/k/./c/../d']) }, { clientConfig: '/k/c.properties' },
      { name: 'n', identityFile: pick(['/k/i', '~/i']), options: [pick(['UserKnownHostsFile=/k/h', 'UserKnownHostsFile=rel', 'Port=1'])] },
      { tunnel: { identityFile: '/k/t', options: ['UserKnownHostsFile=~/th'] } }, { localPort: port() },
      { credentials: { password: { from: 'file', key: pick(['/k/pw', '~/pw', 'rel', 7]) } } }, { a: [[{ from: 'file', key: '/k/deep' }]] },
    ]);
    const list = () => (next(6) === 0 ? pick([{}, 'x', 5]) : Array.from({ length: next(3) }, entry));
    const out = {};
    for (let i = next(5); i >= 0; i -= 1) {
      const key = pick(['ssh', 'kubernetes', 'kafka', 'http', 'redis', 'mongodb', 'portforwards', 'targets', 'extraCaFiles', 'other']);
      if (key === 'portforwards') out[key] = { ssh: list(), kubernetes: list() };
      else if (key === 'targets') out[key] = { kubernetes: list(), ssh: list(), portforwards: { ssh: list() } };
      else if (key === 'extraCaFiles') out[key] = pick([['/c/a', '~/c/b', 'rel', '', 5, null], '/c/no-list', ['/c/./d', '/c/d']]);
      else out[key] = list();
    }
    return JSON.stringify(out);
  };
  const text = () => {
    const kind = next(10);
    if (kind < 4) return pick(bases);
    if (kind < 7) return partial();
    return changed();
  };
  const target = () => pick([
    null, {}, 'x', { kind: pick(['kubernetes', 'ssh', 'redis', 'local']), name: 'n', proxyPort: port() },
    { kind: 'kubernetes', tunnel: { localPort: port() } }, { proxyPort: port() },
  ]);
  return () => {
    const files = {};
    if (next(8) !== 0) files['inventory.json'] = text();
    for (const name of ['ops', 'shop', 'web']) if (next(2) === 0) files[`projects/${name}.json`] = text();
    if (next(6) === 0) files['projects/default.json'] = text();
    if (next(10) === 0) files['projects/Bad Name.json'] = '[';
    // A folder in place of a file, or a link to a file that is gone.
    if (next(20) === 0) files[`projects/${pick(['odd', 'ops'])}.json`] = pick([{ folder: true }, { link: '/nowhere/x' }]);
    const sessions = [];
    for (const project of [null, 'ops', 'shop', 'gone']) {
      if (next(3) !== 0) continue;
      const session = { version: 1, pid: next(8) === 0 ? 2147483000 : '@PID', startedAt: 't' };
      if (next(8) !== 0) session.targets = Array.from({ length: next(4) }, target);
      if (next(2) === 0) session.forwardPorts = next(8) === 0 ? 'x' : Array.from({ length: next(4) }, port);
      sessions.push([project, session]);
    }
    return { files, sessions, own: pick([null, null, 'ops', 'shop', 'default', 'none']) };
  };
}

const said = (run) => {
  try {
    return run();
  } catch (err) {
    return { error: err.message };
  }
};

export function worldAnswer(world, recording, urlsOf) {
  const calls = recording();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-world-'));
  const env = withProject({ KSPROXY_CONFIG_DIR: path.join(root, 'cfg'), KSPROXY_STATE_DIR: path.join(root, 'st') }, world.own ?? undefined);
  const urls = [];
  for (const [name, content] of Object.entries(world.files)) {
    const file = path.join(root, 'cfg', name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    if (typeof content === 'string') {
      fs.writeFileSync(file, content);
      try {
        urls.push(...urlsOf(JSON.parse(fs.readFileSync(file, 'utf8'))));
      } catch {
        // not JSON
      }
    } else if (content.folder) fs.mkdirSync(file, { recursive: true });
    else fs.symlinkSync(content.link, file);
  }
  for (const [project, session] of world.sessions) {
    const folder = sessionDir(withProject(env, project ?? undefined));
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(path.join(folder, 'session.json'), JSON.stringify({ ...session, pid: session.pid === '@PID' ? process.pid : session.pid }));
  }
  const others = said(() => projects.otherInventories(env));
  const out = { others };
  if (!others.error) {
    const ports = said(() => projects.usedPorts(env, others));
    out.readable = said(() => projects.readableInventories(env));
    // A whole number that no i64 holds is no port that a target can have: Rust does not keep it.
    out.used = ports.error ? ports : { used: [...ports.used].filter(([p]) => Math.abs(p) < 1e18), unreadable: ports.unreadable, reason: ports.reason };
    out.secretFiles = said(() => projects.otherSecretFiles(others));
    out.variables = said(() => projects.everyCredential(env, others));
    if (!ports.error) {
      out.taken = [undefined, 9999, ...PORTS].map((p) => projects.portTaken(p, ports));
      const own = said(() => inventory.loadInventory(path.join(root, 'cfg', world.own === null || world.own === 'default' ? 'inventory.json' : `projects/${world.own}.json`)));
      if (own.error) out.own = own;
      else {
        out.own = {
          every: said(() => projects.everySecretFile(own, others)),
          problems: KINDS.flatMap((kind) => own[kind.key].map((t) => projects.portProblem(kind, t, ports))),
        };
      }
    }
  }
  const answered = JSON.stringify(out).replaceAll(root, '@R');
  fs.rmSync(root, { recursive: true, force: true });
  const seen = new Set();
  const kinds = calls().filter((call) => {
    const key = JSON.stringify([call.k, call.f, call.a]);
    return !seen.has(key) && seen.add(key);
  });
  // The folder of the recording gives way in what the kinds were asked, too.
  const fixed = JSON.parse(JSON.stringify(kinds).replaceAll(root, '@R'));
  return { world, kinds: fixed, urls, out: answered };
}
