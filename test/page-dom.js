// A small stand-in for the document of a browser, for the tests of the page modules (src/web/page). It keeps what dom.js
// uses: nodes with children, attributes, a style, a text, events that rise to the document, and a list of every node
// that was changed, so that a test can say that a node that stays was not touched. It parses nothing: no markup.

class FakeNode {
  constructor(doc, tag) {
    this.doc = doc;
    this.tagName = tag.toUpperCase();
    this.childNodes = [];
    this.parentNode = null;
    this.attributes = new Map();
    this.styleValues = {};
    this.style = new Proxy(this.styleValues, {
      set: (values, name, value) => {
        doc.touched.push(this);
        values[name] = value;
        return true;
      },
    });
    this.scrollTop = 0;
    this.scrollLeft = 0;
    this.rect = { top: 0, bottom: 0 };
    this.scrolledIntoView = [];
    this.valueText = '';
    this.text = '';
    this.listeners = new Map();
  }

  get firstChild() {
    return this.childNodes[0] ?? null;
  }

  get nextSibling() {
    const list = this.parentNode.childNodes;
    return list[list.indexOf(this) + 1] ?? null;
  }

  get value() {
    return this.valueText;
  }

  set value(text) {
    this.doc.touched.push(this);
    this.valueText = text;
  }

  get textContent() {
    return this.childNodes.length === 0 ? this.text : this.childNodes.map((child) => child.textContent).join('');
  }

  set textContent(text) {
    this.doc.touched.push(this);
    for (const child of this.childNodes) child.parentNode = null;
    this.childNodes = [];
    this.text = String(text);
  }

  insertBefore(node, ref) {
    this.doc.touched.push(this, node);
    if (node.parentNode !== null) node.parentNode.childNodes.splice(node.parentNode.childNodes.indexOf(node), 1);
    const at = ref === null ? this.childNodes.length : this.childNodes.indexOf(ref);
    this.childNodes.splice(at, 0, node);
    node.parentNode = this;
    return node;
  }

  removeChild(node) {
    this.doc.touched.push(this, node);
    this.childNodes.splice(this.childNodes.indexOf(node), 1);
    node.parentNode = null;
    return node;
  }

  setAttribute(name, value) {
    this.doc.touched.push(this);
    if (name.toLowerCase() === 'style') throw new Error('setAttribute style');
    this.attributes.set(name, value);
  }

  getAttribute(name) {
    return this.attributes.get(name) ?? null;
  }

  removeAttribute(name) {
    this.doc.touched.push(this);
    this.attributes.delete(name);
  }

  // Only selectors of the form [name] and [name="value"] are known, which is all the page uses.
  matchesSelector(selector) {
    const [, name, value] = /^\[([\w-]+)(?:="([^"]*)")?\]$/.exec(selector);
    return this.attributes.has(name) && (value === undefined || this.attributes.get(name) === value);
  }

  closest(selector) {
    for (let node = this; node !== null; node = node.parentNode) {
      if (node.matchesSelector !== undefined && node.matchesSelector(selector)) return node;
    }
    return null;
  }

  // A dialog, as far as the page uses one: showModal opens it (the attribute open), close closes it. The events that a
  // browser fires on a dialog (cancel, close) are fired by the test with doc.fire. How often each was called is counted.
  get open() {
    return this.attributes.has('open');
  }

  showModal() {
    if (this.tagName !== 'DIALOG') throw new Error('showModal on a node that is no dialog');
    if (this.open) throw new Error('showModal on a dialog that is open');
    this.attributes.set('open', '');
    this.modal = true;
    this.opened = (this.opened ?? 0) + 1;
  }

  close() {
    this.attributes.delete('open');
    this.modal = false;
    this.closed = (this.closed ?? 0) + 1;
  }

  getBoundingClientRect() {
    return this.rect;
  }

  scrollIntoView(options) {
    this.scrolledIntoView.push(options);
  }

  focus() {
    this.doc.activeElement = this;
  }

  find(selector) {
    for (const child of this.childNodes) {
      if (child.matchesSelector(selector)) return child;
      const found = child.find(selector);
      if (found !== null) return found;
    }
    return null;
  }

  findAll(match, found = []) {
    for (const child of this.childNodes) {
      if (match(child)) found.push(child);
      child.findAll(match, found);
    }
    return found;
  }
}

export class FakeDocument {
  constructor() {
    this.touched = [];
    this.activeElement = null;
    this.created = 0;
    this.listeners = new Map();
    this.body = new FakeNode(this, 'body');
    this.body.text = 'old text of the file';
  }

  createElement(tag) {
    this.created += 1;
    return new FakeNode(this, tag);
  }

  // A node of another space (the SVG shapes of the icons): it keeps the space it was made in, and its tag as it was given.
  createElementNS(space, tag) {
    this.created += 1;
    const node = new FakeNode(this, tag);
    node.tagName = tag;
    node.space = space;
    return node;
  }

  addEventListener(type, fn, capture = false) {
    this.listeners.set(`${type}${capture ? ' capture' : ''}`, fn);
  }

  querySelector(selector) {
    return this.body.find(selector);
  }

  // Fires an event on a node (or on the document when it is none): it rises to the document's listener. The page
  // listens once on the document, so one call is enough; scroll is listened for in the capture phase.
  fire(type, target, extra = {}) {
    const event = {
      type, target, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...extra,
    };
    const fn = this.listeners.get(type) ?? this.listeners.get(`${type} capture`);
    if (fn !== undefined) fn(event);
    return event;
  }

  // The text that a node shows, of its whole tree.
  static text(node) {
    return node.textContent;
  }
}

// Every node of a tree below node whose tag is tag.
export const byTag = (node, tag) => node.findAll((child) => child.tagName.toUpperCase() === tag.toUpperCase());

// The nodes that match a function, as a list.
export const nodesWhere = (node, match) => node.findAll(match);

// A clock with timers that run only when the test moves it: setTimeout, clearTimeout, now, and advance(ms).
export function fakeClock(start = 1_800_000_000_000) {
  let now = start;
  let next = 1;
  const timers = new Map();
  return {
    now: () => now,
    setTimeout(fn, ms) {
      const id = next;
      next += 1;
      timers.set(id, { fn, at: now + ms });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    // Moves the time on by ms, running every timer that falls due, in order, also those they set.
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        const due = [...timers].filter(([, timer]) => timer.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (due === undefined) break;
        timers.delete(due[0]);
        now = Math.max(now, due[1].at);
        due[1].fn();
        // Let the promises that the timer started run before the next one.
        for (let i = 0; i < 5; i += 1) await Promise.resolve();
      }
      now = end;
    },
    pending: () => timers.size,
  };
}

// The pieces of text that a rendered node shows, one for each node that holds text itself.
export function texts(node) {
  const own = node.childNodes.length === 0 && node.text !== '' ? [node.text] : [];
  return [...own, ...node.childNodes.flatMap(texts)];
}

// Every tag that a rendered tree holds.
export const tagsOf = (node) => new Set([node.tagName, ...node.childNodes.flatMap((child) => [...tagsOf(child)])]);
