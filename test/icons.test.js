import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { PORT_GLYPH, PORT_KIND } from '../src/log/audit.js';
import { ICON_NAMES, ICONS } from '../src/kinds/icons.js';
import { KINDS } from '../src/kinds/index.js';

// The font of ksproxy's own icons (src/start-screen/icons.ttf), which scripts/build-icons.py makes from assets/icons/*.svg.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const FONT = fs.readFileSync(path.join(ROOT, 'src', 'start-screen', 'icons.ttf'));
const declared = () => [...KINDS.map((kind) => [kind.label, kind.glyph]), [PORT_KIND, PORT_GLYPH]].filter(([, glyph]) => glyph !== undefined);

function tables(font) {
  const found = {};
  for (let i = 0; i < font.readUInt16BE(4); i += 1) {
    const at = 12 + 16 * i;
    found[font.toString('latin1', at, at + 4)] = font.readUInt32BE(at + 8);
  }
  return found;
}

// Code point to glyph number, from every subtable of the cmap: format 12, or format 4 with no code but the one that ends it.
function cmap(font) {
  const at = tables(font).cmap;
  const map = new Map();
  for (let i = 0; i < font.readUInt16BE(at + 2); i += 1) {
    const sub = at + font.readUInt32BE(at + 8 + 8 * i);
    if (font.readUInt16BE(sub) === 4) {
      assert.equal(font.readUInt16BE(sub + 6), 2);
      continue;
    }
    assert.equal(font.readUInt16BE(sub), 12);
    for (let g = 0; g < font.readUInt32BE(sub + 12); g += 1) {
      const group = sub + 16 + 12 * g;
      const first = font.readUInt32BE(group);
      for (let code = first; code <= font.readUInt32BE(group + 4); code += 1) map.set(code, font.readUInt32BE(group + 8) + code - first);
    }
  }
  return map;
}

// The number of contours of a glyph; 0 for an empty one.
function contours(font, glyph) {
  const { head, loca, glyf } = tables(font);
  const long = font.readInt16BE(head + 50) === 1;
  const offset = (n) => (long ? font.readUInt32BE(loca + 4 * n) : 2 * font.readUInt16BE(loca + 2 * n));
  return offset(glyph) === offset(glyph + 1) ? 0 : font.readInt16BE(glyf + offset(glyph));
}

test('the code points are 17 in a row from U+100000, one per name of the list', () => {
  assert.equal(ICON_NAMES.length, 17);
  assert.deepEqual(ICON_NAMES.map((name) => ICONS[name].codePointAt(0)), ICON_NAMES.map((name, i) => 0x100000 + i));
});

test('each kind with a glyph, and the ports of the owner, declare the icon of their label', () => {
  for (const [label, glyph] of declared()) assert.equal(glyph, ICONS[label], label);
  assert.deepEqual(declared().map(([label]) => label).sort(), [...ICON_NAMES].sort());
});

test('each kind with a glyph has a drawing in assets/icons, and each drawing is of such a kind', () => {
  const drawings = fs.readdirSync(path.join(ROOT, 'assets', 'icons')).filter((name) => name.endsWith('.svg'));
  assert.deepEqual(drawings.sort(), declared().map(([label]) => `${label}.svg`).sort());
});

test('the font holds exactly the code points that the kinds declare, each with a glyph that has contours', () => {
  const map = cmap(FONT);
  assert.deepEqual([...map.keys()].sort((a, b) => a - b), declared().map(([, glyph]) => glyph.codePointAt(0)).sort((a, b) => a - b));
  for (const [code, glyph] of map) assert.ok(contours(FONT, glyph) > 0, code.toString(16));
});

test('the font is named ksproxy icons, is small, and each icon takes one cell of 0.6 em', () => {
  assert.ok(FONT.length < 20000, `${FONT.length} bytes`);
  assert.ok(FONT.includes(Buffer.from('ksproxy icons', 'utf16le').swap16()));
  const { head, hmtx, hhea } = tables(FONT);
  const em = FONT.readUInt16BE(head + 18);
  const metrics = FONT.readUInt16BE(hhea + 34);
  for (const glyph of cmap(FONT).values()) assert.equal(FONT.readUInt16BE(hmtx + 4 * Math.min(glyph, metrics - 1)), 0.6 * em);
});

test('the font says that it may be installed, names ksproxy as its vendor and is the regular style', () => {
  const at = tables(FONT)['OS/2'];
  assert.equal(FONT.readUInt16BE(at + 8), 0);
  assert.equal(FONT.toString('latin1', at + 58, at + 62), 'KSPX');
  assert.equal(FONT.readUInt16BE(at + 62), 0x40);
});
