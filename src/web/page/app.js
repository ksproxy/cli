import { start } from './run.js';
import { themeStore } from './theme.js';

// The entry of the page: gives start what the browser has.
start({
  doc: document,
  win: window,
  location,
  history,
  storage: () => sessionStorage,
  theme: themeStore(document),
  clipboard: () => navigator.clipboard,
  fetch: (path, options) => fetch(path, options),
  setTimeout: (fn, ms) => setTimeout(fn, ms),
  clearTimeout: (id) => clearTimeout(id),
  now: () => Date.now(),
});
