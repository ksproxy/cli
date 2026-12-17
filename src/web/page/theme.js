// The theme of the page: System (the setting of the system decides, the default), Light or Dark. The choice is kept in a
// cookie of the host of the page (a cookie ignores the port, and the port changes at each start, so a storage of the page
// would forget it). The cookie holds the word light or dark and nothing else, lasts one year, is sent only to the same site
// (SameSite=Strict), and is never read by the server. Light and Dark are set as data-theme on the root, which Pico and
// style.css follow; System has no data-theme, so the setting of the system decides. theme-init.js sets it before the first draw.

export const THEMES = Object.freeze(['system', 'light', 'dark']);
const NAME = 'ksproxy-theme';
const YEAR = 31536000;

// The choice that a cookie text holds: light or dark, else system.
export function readTheme(cookie) {
  const found = new RegExp(`(?:^|; )${NAME}=(light|dark)(?:;|$)`).exec(cookie);
  return found === null ? 'system' : found[1];
}

// The theme after this one, in the order System, Light, Dark.
export const nextTheme = (choice) => THEMES[(THEMES.indexOf(choice) + 1) % THEMES.length];

// What the page has of the choice: get and set, on the document it is given. A browser that does not let a cookie be read
// or written leaves the choice for this page only.
export function themeStore(doc) {
  let held = 'system';
  return {
    get() {
      try {
        held = readTheme(doc.cookie);
      } catch {
        // no cookie: the choice is held in this variable
      }
      return held;
    },
    set(choice) {
      held = choice;
      if (choice === 'system') doc.documentElement.removeAttribute('data-theme');
      else doc.documentElement.setAttribute('data-theme', choice);
      try {
        doc.cookie = choice === 'system' ? `${NAME}=; Max-Age=0; Path=/; SameSite=Strict` : `${NAME}=${choice}; Max-Age=${YEAR}; Path=/; SameSite=Strict`;
      } catch {
        // no cookie: the choice lasts until the page is closed
      }
    },
  };
}
