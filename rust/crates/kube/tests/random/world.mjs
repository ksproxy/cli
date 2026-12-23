// The folders and files that the calls name, the same on both sides: random.rs builds them again from this list.
// [kind, path below the world, the end of a link]
import fs from 'node:fs';
import path from 'node:path';

export const WORLD = [
  ['f', 'cwd/file.yaml'], ['f', 'cwd/sub/inner.yaml'], ['f', 'roots/a.yaml'], ['f', 'roots/dir/b.yaml'], ['f', 'roots/.env'],
  ['f', 'files/app.properties'], ['f', 'files/dir/x.conf'], ['f', 'files/id_rsa'], ['f', 'files/sub/.env'], ['f', 'outside/o.yaml'],
  ['f', 'state/session/private/web1.identityFile'], ['f', 'cfg/inventory.json'],
  ['l', 'cwd/link', '../outside/o.yaml'], ['l', 'cwd/st', '../state'], ['l', 'roots/out', '../outside/o.yaml'],
  ['l', 'roots/in', 'a.yaml'], ['l', 'files/out', '../outside'], ['l', 'files/dir2/l', '../app.properties'],
];

export function build(world) {
  for (const [kind, name, to] of WORLD) {
    const full = path.join(world, name);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    if (kind === 'f') fs.writeFileSync(full, 'x\n');
    else fs.symlinkSync(to, full);
  }
}
