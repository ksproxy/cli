// Which panels of the left column of Targets are folded: each panel and each project group of the list folds by its
// heading. The choice is kept in a cookie of the host of the page, as the theme is (theme.js), so that a new start, with a
// new port, keeps it. The cookie `ksproxy-panels` holds a list of items, each `c:KEY` (this panel was closed by the person)
// or `o:KEY` (opened by the person, where the phone closes it at the start), joined with dots. A key is rules, allow, block,
// settings or secrets, or, for a project group, the letter g and six hex digits of a small hash of the project name, so that
// no name of a project is in the cookie. It lasts one year, is sent only to the same site (SameSite=Strict), and the server
// never reads it. A browser that does not give a cookie keeps the choice for this page only.

const NAME = 'ksproxy-panels';
const YEAR = 31536000;
// At most this many items are read or written, so that the cookie stays small.
export const MAX_ITEMS = 60;
// On a phone these panels are closed until the person opens them.
export const PHONE_CLOSED = Object.freeze(['settings', 'secrets']);
const ITEM = /^([co]):([a-z][a-z0-9]{0,7})$/;

// The key of the group of a project: g and six hex digits (24 bits) of the FNV-1a hash of its name.
export function groupKey(project) {
  let hash = 0x811c9dc5;
  for (let i = 0; i < project.length; i += 1) hash = Math.imul(hash ^ project.charCodeAt(i), 0x01000193);
  return `g${((hash >>> 0) & 0xffffff).toString(16).padStart(6, '0')}`;
}

export const newPanels = () => ({ c: [], o: [] });

// The choices that a cookie text holds; an item that is not understood is dropped, and a key in both lists is closed.
export function readPanels(cookie) {
  const found = new RegExp(`(?:^|; )${NAME}=([^;]*)`).exec(cookie);
  const panels = newPanels();
  if (found === null) return panels;
  for (const item of found[1].split('.').slice(0, MAX_ITEMS)) {
    const parts = ITEM.exec(item);
    if (parts !== null && !panels[parts[1]].includes(parts[2])) panels[parts[1]].push(parts[2]);
  }
  panels.o = panels.o.filter((key) => !panels.c.includes(key));
  return panels;
}

// The text of the cookie for these choices, and the whole setting of the cookie (empty choices remove it).
export const panelText = (panels) => [...panels.c.map((key) => `c:${key}`), ...panels.o.map((key) => `o:${key}`)].slice(0, MAX_ITEMS).join('.');
export const cookieOf = (panels) => (panelText(panels) === '' ? `${NAME}=; Max-Age=0; Path=/; SameSite=Strict` : `${NAME}=${panelText(panels)}; Max-Age=${YEAR}; Path=/; SameSite=Strict`);

// Whether a panel is open: what the person chose, else the start (all open, but on a phone Settings and Secrets).
export function isOpen(panels, key, phone) {
  if (panels.c.includes(key)) return false;
  if (panels.o.includes(key)) return true;
  return !(phone && PHONE_CLOSED.includes(key));
}

// The choices after the person pressed the heading of a panel: only a state that differs from the start is kept.
export function toggled(panels, key, phone) {
  const open = !isOpen(panels, key, phone);
  const next = { c: panels.c.filter((one) => one !== key), o: panels.o.filter((one) => one !== key) };
  if (open !== !(phone && PHONE_CLOSED.includes(key))) next[open ? 'o' : 'c'].push(key);
  return next;
}

// What the page has of the choices: get and set, on the document it is given.
export function panelStore(doc) {
  let held = newPanels();
  return {
    get() {
      try {
        held = readPanels(doc.cookie);
      } catch {
        // no cookie: the choices are held in this variable
      }
      return held;
    },
    set(panels) {
      held = panels;
      try {
        doc.cookie = cookieOf(panels);
      } catch {
        // no cookie: the choices last until the page is closed
      }
    },
  };
}
