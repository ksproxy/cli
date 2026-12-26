import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import sea from 'node:sea';
import { fileURLToPath } from 'node:url';
import { IN_PROGRAM } from '../../cli/self.js';

// ksproxy start --interactive shows the icons of src/kinds/icons.js, so before its screen opens it copies the font that draws
// them into the fonts folder of the user. It writes that one file and nothing else, runs no program, and a failure says
// nothing: the screen then opens as it would without it.

export const ICON_FILE = 'ksproxy-icons.ttf';
// The name of the font among the assets of a program file, which scripts/build-binary.mjs puts there.
export const ICON_ASSET = 'icons.ttf';
// A running start reads the font at this path when its screen opens.
export const ICON_SOURCE = fileURLToPath(new URL('../../start-screen/icons.ttf', import.meta.url));

// The bytes of the font: of the file of ICON_SOURCE, or inside a program file of the program.
export function iconBytes(inProgram = IN_PROGRAM, assets = sea) {
  return inProgram ? Buffer.from(assets.getAsset(ICON_ASSET)) : fs.readFileSync(ICON_SOURCE);
}

// The fonts folder of the user, or null: another platform than macOS and Linux, or no home folder.
export function fontsFolder(platform, env) {
  if (platform !== 'darwin' && platform !== 'linux') return null;
  if (platform === 'linux' && path.isAbsolute(env.XDG_DATA_HOME ?? '')) return path.join(env.XDG_DATA_HOME, 'fonts');
  if (!path.isAbsolute(env.HOME ?? '')) return null;
  return platform === 'darwin' ? path.join(env.HOME, 'Library', 'Fonts') : path.join(env.HOME, '.local', 'share', 'fonts');
}

// Writes through a temporary file of the same folder and a rename, mode 0644.
function writeFont(file, bytes) {
  const temporary = `${file}.${process.pid}.${randomBytes(6).toString('hex')}.tmp`;
  try {
    fs.writeFileSync(temporary, bytes, { flag: 'wx', mode: 0o644 });
    fs.chmodSync(temporary, 0o644);
    fs.renameSync(temporary, file);
  } catch (err) {
    // What had that name before is not ours to remove.
    if (err.code !== 'EEXIST') fs.rmSync(temporary, { force: true });
    throw err;
  }
}

// Puts the font into the fonts folder. Gives the path of the file it wrote, or null: the file holds these bytes already,
// something else than a regular file is there, there is no fonts folder, or it could not be written.
export function installIcons({
  env, platform, bytes, read = iconBytes,
}) {
  try {
    const folder = fontsFolder(platform, env);
    if (folder === null) return null;
    const font = bytes ?? read();
    const file = path.join(folder, ICON_FILE);
    if (fs.mkdirSync(folder, { recursive: true }) !== undefined) fs.chmodSync(folder, 0o755);
    // What stands there already: a symlink is not followed.
    const found = fs.lstatSync(file, { throwIfNoEntry: false });
    if (found !== undefined && (!found.isFile() || (found.size === font.length && fs.readFileSync(file).equals(font)))) return null;
    writeFont(file, font);
    return file;
  } catch {
    return null;
  }
}
