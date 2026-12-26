#!/usr/bin/env python3
"""Builds src/start-screen/icons.ttf, the font of ksproxy's own icons, from assets/icons/*.svg.

Run it by hand after a change to a drawing or to the list in src/kinds/icons.js; no test and no CI runs it. It needs
fontTools and skia-pathops from PyPI (neither is a dependency of ksproxy), and node for the list:

    python3 -m venv /tmp/icons && /tmp/icons/bin/pip install fonttools==4.69.1 skia-pathops==0.9.2
    /tmp/icons/bin/python scripts/build-icons.py

skia-pathops is Skia's path operations, kept by the fontTools project: it turns each stroke into a filled outline and
joins the outlines of an icon into one. Only the elements that the drawings use are read: path, circle, ellipse, rect.
"""
import json
import pathlib
import subprocess
import sys
import xml.etree.ElementTree as ET

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.timeTools import epoch_diff
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib.tables.O_S_2f_2 import Panose

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / 'src' / 'start-screen' / 'icons.ttf'
FAMILY = 'ksproxy icons'

# Font units, 1000 in an em. A cell of a usual monospace font is 0.6 em wide.
UNITS = 1000
ADVANCE = 600
# One unit of the 24x24 grid of the drawings, in font units: the same for every icon, so that all strokes are alike.
SCALE = 30
# The grid row that stands on the baseline, and the grid column that stands in the middle of the cell.
BASE_ROW = 21.5
MIDDLE = 12
ASCENT = 800
DESCENT = 200
# The date in the font, 2026-01-01: a fixed one, so that the same drawings give the same bytes.
DATE = 1767225600 - epoch_diff


def number(element, name, default=None):
    value = element.get(name)
    if value is None:
        if default is None:
            sys.exit(f'{element.tag} has no {name}')
        return default
    return float(value)


def ellipse_data(cx, cy, rx, ry):
    return f'M{cx - rx} {cy}A{rx} {ry} 0 1 0 {cx + rx} {cy}A{rx} {ry} 0 1 0 {cx - rx} {cy}Z'


def rect_data(x, y, w, h, r):
    if r == 0:
        return f'M{x} {y}H{x + w}V{y + h}H{x}Z'
    return (f'M{x + r} {y}H{x + w - r}A{r} {r} 0 0 1 {x + w} {y + r}V{y + h - r}A{r} {r} 0 0 1 {x + w - r} {y + h}'
            f'H{x + r}A{r} {r} 0 0 1 {x} {y + h - r}V{y + r}A{r} {r} 0 0 1 {x + r} {y}Z')


def path_data(element):
    kind = element.tag.split('}')[-1]
    if kind == 'path':
        return element.get('d')
    if kind == 'circle':
        r = number(element, 'r')
        return ellipse_data(number(element, 'cx'), number(element, 'cy'), r, r)
    if kind == 'ellipse':
        return ellipse_data(*(number(element, name) for name in ('cx', 'cy', 'rx', 'ry')))
    if kind == 'rect':
        return rect_data(*(number(element, name) for name in ('x', 'y', 'width', 'height')), number(element, 'rx', 0))
    sys.exit(f'an element the script does not read: {kind}')


def outline(svg):
    """The filled outline of a drawing, on the grid: the strokes of its elements, and its dots, as one path."""
    root = ET.parse(svg).getroot()
    width = float(root.get('stroke-width'))
    parts = []
    for element in root:
        path = pathops.Path()
        parse_path(path_data(element), path.getPen())
        if element.get('fill') != 'currentColor':
            path.stroke(width, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
        path.convertConicsToQuads()
        parts.append(path)
    joined = pathops.Path()
    pathops.union([contour for part in parts for contour in part.contours], joined.getPen())
    return joined


def glyph(path):
    pen = TTGlyphPen(None)
    # The y axis of SVG points down, that of a font up.
    place = TransformPen(Cu2QuPen(pen, 0.5, reverse_direction=True), (SCALE, 0, 0, -SCALE, ADVANCE / 2 - MIDDLE * SCALE, BASE_ROW * SCALE))
    path.draw(place)
    return pen.glyph()


def main():
    listed = subprocess.run(
        ['node', '--input-type=module', '-e', "const { ICONS } = await import('./src/kinds/icons.js'); console.log(JSON.stringify(ICONS));"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    )
    icons = json.loads(listed.stdout)
    drawings = sorted(path.stem for path in (ROOT / 'assets' / 'icons').glob('*.svg'))
    if drawings != sorted(icons):
        sys.exit(f'assets/icons and src/kinds/icons.js name different icons: {drawings} {sorted(icons)}')

    names = ['.notdef', *icons]
    glyphs = {'.notdef': TTGlyphPen(None).glyph()}
    for name in icons:
        glyphs[name] = glyph(outline(ROOT / 'assets' / 'icons' / f'{name}.svg'))

    font = FontBuilder(UNITS, isTTF=True)
    font.setupGlyphOrder(names)
    font.setupCharacterMap({ord(sign): name for name, sign in icons.items()})
    font.setupGlyf(glyphs)
    table = font.font['glyf']
    font.setupHorizontalMetrics({name: (ADVANCE, getattr(table[name], 'xMin', 0)) for name in names})
    font.setupHorizontalHeader(ascent=ASCENT, descent=-DESCENT)
    font.setupNameTable({'familyName': FAMILY, 'styleName': 'Regular', 'uniqueFontIdentifier': f'{FAMILY} Regular',
                         'fullName': FAMILY, 'psName': 'ksproxy-icons', 'version': 'Version 1.0'})
    font.setupOS2(sTypoAscender=ASCENT, sTypoDescender=-DESCENT, sTypoLineGap=0, usWinAscent=ASCENT, usWinDescent=DESCENT,
                  sCapHeight=700, sxHeight=520,
                  # Installable without limits, the vendor ksproxy, the regular style.
                  fsType=0, achVendID='KSPX', fsSelection=0x40,
                  panose=Panose(bFamilyType=2, bProportion=9))
    font.setupPost(isFixedPitch=1, keepGlyphNames=False)
    # The same bytes from the same drawings, on any day: ksproxy writes the font again only when its bytes change.
    font.font.recalcTimestamp = False
    font.font['head'].created = font.font['head'].modified = DATE
    font.save(OUT)
    print(f'{OUT.relative_to(ROOT)}: {OUT.stat().st_size} bytes, {len(icons)} icons')


if __name__ == '__main__':
    main()
