// The icons of the page, as data: a name gives a tree for dom.js, made of the SVG shapes that dom.js knows (svg, path,
// circle, rect, line, polyline, g). Pure: no node, no text of a person, no address. Each icon is drawn on a 24 by 24 square
// with the colour of the text around it (currentColor), so it follows the light and the dark setting, and it is hidden from
// a screen reader: the button that holds it has the name (aria-label) and the tooltip (title).

const LINE = { fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' };
const SOLID = { fill: 'currentColor', stroke: 'none' };

// The can of a database, and the thin line of the letter on it.
const DATABASE = [['path', { d: 'M4 5.5a8 3 0 0016 0a8 3 0 00-16 0' }], ['path', { d: 'M4 5.5v13c0 1.7 3.6 3 8 3s8-1.3 8-3v-13' }]];
const THIN = { 'stroke-width': 1.6 };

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
  left: [['polyline', { points: '15 6 9 12 15 18' }]],
  right: [['polyline', { points: '9 6 15 12 9 18' }]],
  // Lines of text with ragged ends: the command laid out (Pretty).
  lines: [['path', { d: 'M4 6h16M4 10h10M4 14h16M4 18h10' }]],
  sun: [['circle', { cx: 12, cy: 12, r: 4 }], ['path', { d: 'M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4' }]],
  moon: [['path', { d: 'M20 14.5A8 8 0 019.5 4a8 8 0 1010.5 10.5z' }]],
  monitor: [['rect', { x: 3, y: 4, width: 18, height: 12, rx: 1.5 }], ['path', { d: 'M9 20h6M12 16v4' }]],
  // A prompt: the chevron and the line after it.
  terminal: [['polyline', { points: '5 7 10 12 5 17' }], ['line', { x1: 12, y1: 18, x2: 19, y2: 18 }]],
  // A flask: the test of a rule or of a call. And a circle with an i: a note that a click shows.
  flask: [['path', { d: 'M9 3h6M10 3v6l-5.5 9.5A2 2 0 006.2 21h11.6a2 2 0 001.7-2.5L14 9V3M7.5 15h9' }]],
  info: [['circle', { cx: 12, cy: 12, r: 9 }], ['path', { d: 'M12 11v5M12 7.5v.01' }]],
  braces: [['path', { d: 'M8 4c-3 0-3 2-3 4s0 4-2 4c2 0 2 2 2 4s0 4 3 4M16 4c3 0 3 2 3 4s0 4 2 4c-2 0-2 2-2 4s0 4-3 4' }]],
  // The kinds: one icon for each label of a kind in src/kinds, drawn for this page, and one for a label that no icon is made for.
  'k-ssh': [['rect', { x: 3, y: 4, width: 18, height: 16, rx: 2 }], ['path', { d: 'M7 10l3 2.5L7 15M12 15.5h5' }]],
  'k-kube': [['path', { d: 'M12 2.5l8.5 4.75v9.5L12 21.5l-8.5-4.75v-9.5z' }], ['circle', { cx: 12, cy: 12, r: 2.2 }],
    ['path', { d: 'M12 9.8V5M12 14.2V19M10 10.9L5.8 8.5M14 13.1l4.2 2.4M14 10.9l4.2-2.4M10 13.1l-4.2 2.4' }]],
  'k-loc': [['path', { d: 'M3 6a1 1 0 011-1h5l2 2.5h9a1 1 0 011 1V19a1 1 0 01-1 1H4a1 1 0 01-1-1z' }], ['path', { d: 'M8 11.5l2.5 2L8 15.5M12.5 16H16' }]],
  'k-web': [['circle', { cx: 12, cy: 12, r: 9 }], ['path', { d: 'M12 3a4 9 0 010 18a4 9 0 010-18M3 12h18' }]],
  'k-cmd': [['path', { d: 'M4 7l6 5-6 5M12 19h8' }]],
  'k-es': [['circle', { cx: 10, cy: 10, r: 6.5 }], ['path', { d: 'M15 15l6 6M7 10h6' }]],
  'k-mq': [['rect', { x: 2.5, y: 7, width: 5, height: 10 }], ['rect', { x: 9.5, y: 7, width: 5, height: 10 }], ['path', { d: 'M17 12h4.5M19.5 9.5l2.5 2.5-2.5 2.5' }]],
  'k-rds': [...DATABASE, ['path', { ...THIN, d: 'M10 18V11h2.5a2 2 0 010 4H10M13 15l2 3' }]],
  'k-pg': [...DATABASE, ['path', { ...THIN, d: 'M10 18V11h2.5a2 2 0 010 4H10' }]],
  'k-my': [...DATABASE, ['path', { ...THIN, d: 'M9.5 18V11l2.5 3.5 2.5-3.5v7' }]],
  'k-ora': [...DATABASE, ['circle', { ...THIN, cx: 12, cy: 14.5, r: 3 }]],
  'k-sqlt': [...DATABASE, ['path', { ...THIN, d: 'M14 11.5h-3a1.5 1.5 0 000 3h2a1.5 1.5 0 010 3h-3' }]],
  'k-mgo': [...DATABASE, ['path', { ...THIN, d: 'M15 12.2a3 3 0 100 4.6V14.8h-2' }]],
  'k-cass': [...DATABASE, ['path', { ...THIN, d: 'M14.5 12a3 3 0 100 5' }]],
  'k-kfk': [['circle', { cx: 5.5, cy: 12, r: 2.5 }], ['circle', { cx: 18.5, cy: 5.5, r: 2.5 }], ['circle', { cx: 18.5, cy: 18.5, r: 2.5 }], ['path', { d: 'M8 11l8.5-4.2M8 13l8.5 4.2' }]],
  'k-mcp': [['path', { d: 'M9 2v5M15 2v5M6 7h12v4a6 6 0 01-12 0zM12 17v5' }]],
  'k-ms': [...DATABASE, ['path', { ...THIN, d: 'M9.5 11.5h5M12 11.5V18' }]],
  'k-fwd': [['path', { d: 'M3 9v6M7 12h12M15 8l4 4-4 4' }]],
  'k-other': [['rect', { x: 4, y: 4, width: 16, height: 16, rx: 2 }], ['path', { d: 'M9 12h6' }]],
});

// The full name of the kind that each label of the log stands for (the labels are those of src/kinds, and fwd is that of a
// port forward). A label that is not here gets the icon k-other, or that of the label like, and is its own name.
export const KIND_NAMES = Object.freeze({
  ssh: 'ssh', kube: 'kubernetes', loc: 'local', http: 'http', cmd: 'command', es: 'elasticsearch', mq: 'rabbitmq', rds: 'redis',
  pg: 'postgres', my: 'mysql', ora: 'oracle', sqlt: 'sqlite', mgo: 'mongodb', kfk: 'kafka', cass: 'cassandra', mcp: 'mcp', fwd: 'port forward',
  ms: 'mssql',
});

// The icon and the full name of a kind label.
// (The icon of http is k-web: the name of an icon never holds the letters of an address.)
const ICON_OF = Object.freeze({ http: 'web' });
export const kindOf = (label, like) => {
  if (Object.hasOwn(KIND_NAMES, label)) return { icon: `k-${ICON_OF[label] ?? label}`, name: KIND_NAMES[label] };
  return { icon: like === undefined ? 'k-other' : kindOf(like).icon, name: label };
};

export const ICON_NAMES = Object.freeze(Object.keys(SHAPES));

// The tree of an icon, size units wide and high (18 as a rule); an unknown name is a mistake of the code, not of the data.
export function icon(name, size = 18) {
  if (!Object.hasOwn(SHAPES, name)) throw new Error(`no such icon: ${name}`);
  return ['svg', {
    ...LINE, class: `icon i-${name}`, viewBox: '0 0 24 24', width: size, height: size, 'aria-hidden': 'true', focusable: 'false',
  }, ...SHAPES[name]];
}
