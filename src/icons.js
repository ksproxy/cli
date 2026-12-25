// The icons of the kinds in the list of targets of start --interactive: signs of ksproxy's own font
// (src/start-screen/icons.ttf), in the Supplementary Private Use Area B. This list is the one place for their order:
// the kinds take their sign from ICONS, and scripts/build-icons.py reads ICONS to build the font. A name is the label of a
// kind, or fwd for the ports of the owner, and names a drawing in assets/icons.
export const ICON_NAMES = Object.freeze([
  'ssh', 'kube', 'loc', 'http', 'es', 'mq', 'pg', 'my', 'sqlt', 'ora', 'cass', 'ms', 'rds', 'mgo', 'kfk', 'mcp', 'fwd',
]);
const FIRST = 0x100000;
export const ICONS = Object.freeze(Object.fromEntries(ICON_NAMES.map((name, i) => [name, String.fromCodePoint(FIRST + i)])));
