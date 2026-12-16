import { patch } from '../src/web/page/dom.js';
import { newUi } from '../src/web/page/run.js';
import { apply, newStore, release } from '../src/web/page/store.js';
import { page, routeOf } from '../src/web/page/views.js';
import { FakeDocument } from './page-dom.js';
import { NOW } from './page-world.js';

// A model for the views from stream lines: the lines are taken and the waiting log lines let in. change(ui, data) may
// set what the person chose.
export function modelOf(lines, hash = '#/overview', change = () => {}) {
  const data = newStore();
  for (const line of lines) apply(data, line);
  release(data, 0, false);
  const ui = newUi(routeOf(hash));
  change(ui, data);
  return { data, ui, now: NOW };
}

// The model drawn into a fake document: { doc, root }.
export function draw(model, doc = new FakeDocument()) {
  patch(doc, doc.body, page(model));
  return doc;
}

// The rows of the log table of a drawn page: the texts of the cells of each row.
export const tableRows = (doc) => doc.body.findAll((node) => node.tagName === 'TR' && node.getAttribute('data-act') === 'row')
  .map((row) => row.childNodes.map((cell) => cell.textContent));
