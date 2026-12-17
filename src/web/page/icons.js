// The icons of the page, as data: a name gives a tree for dom.js, made of the SVG shapes that dom.js knows (svg, path,
// circle, rect, line, polyline, g). Pure: no node, no text of a person, no address. Each icon is drawn on a 24 by 24 square
// with the colour of the text around it (currentColor), so it follows the light and the dark setting, and it is hidden from
// a screen reader: the button that holds it has the name (aria-label) and the tooltip (title).

const LINE = { fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' };
const SOLID = { fill: 'currentColor', stroke: 'none' };

// The shapes of each icon.
const SHAPES = Object.freeze({
  search: [['circle', { cx: 11, cy: 11, r: 7 }], ['line', { x1: 16, y1: 16, x2: 21, y2: 21 }]],
  filter: [['path', { d: 'M3 5h18l-7 8v6l-4 2v-8z' }]],
  chevron: [['polyline', { points: '6 9 12 15 18 9' }]],
  pause: [['rect', { ...SOLID, x: 6, y: 5, width: 4, height: 14 }], ['rect', { ...SOLID, x: 14, y: 5, width: 4, height: 14 }]],
  play: [['path', { ...SOLID, d: 'M7 4l13 8-13 8z' }]],
  copy: [['rect', { x: 9, y: 9, width: 12, height: 12 }], ['path', { d: 'M5 15V3h12' }]],
  check: [['polyline', { points: '4 12 10 18 20 6' }]],
  cross: [['g', {}, ['line', { x1: 6, y1: 6, x2: 18, y2: 18 }], ['line', { x1: 18, y1: 6, x2: 6, y2: 18 }]]],
  key: [['circle', { cx: 8, cy: 15, r: 4 }], ['path', { d: 'M11 12l9-9M16 7l3 3' }]],
});

export const ICON_NAMES = Object.freeze(Object.keys(SHAPES));

// The tree of an icon; an unknown name is a mistake of the code, not of the data.
export function icon(name) {
  if (!Object.hasOwn(SHAPES, name)) throw new Error(`no such icon: ${name}`);
  return ['svg', {
    ...LINE, class: `icon i-${name}`, viewBox: '0 0 24 24', width: 18, height: 18, 'aria-hidden': 'true', focusable: 'false',
  }, ...SHAPES[name]];
}
