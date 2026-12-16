// Shows the five design files of this folder in a browser. It is a help for looking at them, not code for ksproxy.
// It reads the source of the page, since a browser moves sc-for and sc-if out of a table, so it needs a web server:
//   cd FOLDER && python3 -m http.server 8000 --bind 127.0.0.1
(() => {
  const VOID = new Set(['area', 'br', 'col', 'hr', 'img', 'input', 'link', 'meta', 'source', 'wbr']);
  const TAG = /<!--[\s\S]*?-->|<(\/?)([a-zA-Z][\w-]*)((?:\s+[^\s=>/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'))?)*)\s*(\/?)>/g;
  const ATTR = /([^\s=>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'))?/g;
  const text = (s) => { const t = document.createElement('textarea'); t.innerHTML = s; return t.value; };

  function parse(source) {
    const root = { kids: [] };
    const open = [root];
    let at = 0;
    const words = (to) => { if (to > at) open.at(-1).kids.push(text(source.slice(at, to))); };
    for (const m of source.matchAll(TAG)) {
      if (m.index < at) continue;
      words(m.index);
      at = m.index + m[0].length;
      if (!m[2]) continue;
      if (m[1]) { while (open.length > 1 && open.pop().tag !== m[2]); continue; }
      const node = { tag: m[2], attrs: [...m[3].matchAll(ATTR)].map((a) => [a[1], text(a[2] ?? a[3] ?? '')]), kids: [] };
      open.at(-1).kids.push(node);
      if (m[2] === 'style') { const end = source.indexOf('</style>', at); node.kids.push(source.slice(at, end)); at = end + 8; }
      else if (!m[4] && !VOID.has(m[2])) open.push(node);
    }
    words(source.length);
    return root.kids;
  }

  const look = (path, scope) => (path === 'true' ? true : path === 'false' ? false
    : path.split('.').reduce((value, key) => value?.[key], scope));
  const ONE = /^\s*\{\{\s*([\w.]+)\s*\}\}\s*$/;
  const value = (raw, scope) => (ONE.test(raw) ? look(raw.match(ONE)[1], scope) : fill(raw, scope));
  const fill = (raw, scope) => raw.replace(/\{\{\s*([\w.]+)\s*\}\}/g, (_, path) => look(path, scope) ?? '');

  function build(kids, scope, parent, ns) {
    for (const kid of kids) {
      if (typeof kid === 'string') { parent.append(fill(kid, scope)); continue; }
      const attr = Object.fromEntries(kid.attrs);
      if (kid.tag === 'sc-for') {
        (value(attr.list, scope) ?? []).forEach((item) => build(kid.kids, { ...scope, [attr.as]: item }, parent, ns));
      } else if (kid.tag === 'sc-if') {
        if (value(attr.value, scope)) build(kid.kids, scope, parent, ns);
      } else if (kid.tag === 'helmet') {
        if (!document.head.querySelector('style')) build(kid.kids, scope, document.head, ns);
      } else {
        const space = kid.tag === 'svg' ? 'http://www.w3.org/2000/svg' : ns;
        const node = document.createElementNS(space, kid.tag);
        build(kid.kids, scope, node, space);
        for (const [name, raw] of kid.attrs) {
          const v = value(raw, scope);
          if (/^on[A-Z]/.test(name)) {
            const event = name === 'onChange' && kid.tag === 'input' ? 'input' : name.slice(2).toLowerCase();
            if (typeof v === 'function') node.addEventListener(event, v);
          } else if (name === 'value' && 'value' in node && kid.tag !== 'option') node.value = v ?? '';
          else if (name !== 'key' && v !== undefined && v !== null) node.setAttribute(name, v);
        }
        parent.append(node);
      }
    }
  }

  window.DCLogic = class {
    constructor(props) { this.props = props; this.state = {}; }
    setState(change) {
      Object.assign(this.state, typeof change === 'function' ? change(this.state) : change);
      this.draw?.();
    }
    forceUpdate() { this.draw?.(); }
  };

  document.addEventListener('DOMContentLoaded', async () => {
    const source = await (await fetch(location.pathname)).text();
    const page = parse(source.slice(source.indexOf('<x-dc>') + 6, source.indexOf('</x-dc>')));
    const code = source.match(/<script type="text\/x-dc"[^>]*>([\s\S]*?)<\/script>/)[1];
    const Component = new Function(`${code}\nreturn Component;`)();
    const app = new Component({});
    const main = document.createElement('div');
    document.body.replaceChildren(main);
    let waiting = false;
    const draw = () => {
      waiting = false;
      const tops = [...main.querySelectorAll('.box')].map((box) => box.scrollTop);
      const next = document.createDocumentFragment();
      build(page, app.renderVals(), next, 'http://www.w3.org/1999/xhtml');
      main.replaceChildren(next);
      main.querySelectorAll('.box').forEach((box, i) => { if (tops[i]) box.scrollTop = tops[i]; });
    };
    app.draw = () => { if (!waiting) { waiting = true; queueMicrotask(draw); } };
    draw();
    app.componentDidMount?.();
  });
})();
