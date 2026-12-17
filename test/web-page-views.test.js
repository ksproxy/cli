import test from 'node:test';
import assert from 'node:assert/strict';
import { prettyOf } from '../src/web/page/pretty.js';
import { agentOf, copyOf, hashOf, olderOf, routeOf, tableRows as rowsHeld, secretCommands, secretRows, shownSecrets, sinceOf } from '../src/web/page/views.js';
import { filterChoices, shownRows } from '../src/web/page/log-table.js';
import { menuOn } from '../src/web/page/dropdown.js';
import { clock } from '../src/web/page/views.js';
import { addOlder } from '../src/web/page/store.js';
import { logFields } from '../src/audit.js';
import { claudeCommand, mcpConfig } from '../src/agent-md.js';
import {
  BIN_PATH, NODE_PATH, NOW, call, logOf, manyProjects, noProject, oneProject, recordOf,
} from './page-world.js';
import { draw, modelOf, tableRows } from './page-model.js';
import { byTag, nodesWhere, tagsOf, texts } from './page-dom.js';

const SCREENS = ['#/overview', '#/targets', '#/logs', '#/secrets', '#/agents', '#/commands'];
const KNOWN_TAGS = new Set(['BODY', 'DIV', 'HEADER', 'SPAN', 'NAV', 'A', 'MAIN', 'H1', 'H2', 'H3', 'P', 'SECTION', 'TABLE', 'THEAD', 'TBODY', 'TR', 'TH', 'TD', 'INPUT', 'SELECT', 'OPTION', 'BUTTON', 'PRE', 'COLGROUP', 'COL', 'DIALOG', 'svg', 'path', 'circle', 'rect', 'line', 'polyline', 'g']);
const joined = (doc) => texts(doc.body).join('\n');

test('each screen draws with no project, with one and with many, and the menu stands on each', () => {
  for (const [label, lines] of [['none', noProject()], ['one', oneProject()], ['many', manyProjects()], ['nothing at all', []]]) {
    for (const hash of SCREENS) {
      const doc = draw(modelOf(lines, hash));
      const text = joined(doc);
      for (const word of ['ksproxy', 'Overview', 'Targets', 'Logs', 'Secrets', 'Agents', 'Commands']) assert.ok(text.includes(word), `${label} ${hash} ${word}`);
      const current = nodesWhere(doc.body, (n) => n.getAttribute('aria-current') === 'page');
      assert.equal(current.length, 1);
      assert.equal(current[0].getAttribute('href'), hash);
      assert.ok([...tagsOf(doc.body)].every((tag) => KNOWN_TAGS.has(tag)), `${label} ${hash}`);
    }
  }
  assert.ok(joined(draw(modelOf(noProject(), '#/overview'))).includes('No logs'));
  assert.ok(joined(draw(modelOf(noProject(), '#/secrets'))).includes('No secrets'));
});

test('Overview: what needs him, a lane for each target, the table, projects, port forwards and the listener', () => {
  const doc = draw(modelOf(manyProjects()));
  const text = joined(doc);
  assert.ok(text.includes('billing/cache down 13:41'));
  assert.ok(text.includes('default/web2 down 13:41'));
  assert.ok(text.includes('INVOICES_API_KEY missing'));
  assert.ok(text.includes('shop cannot read the inventory'));
  assert.ok(/Token \d{4}-\d{2}-\d{2}/.test(text), 'a token that ends soon');
  assert.equal(nodesWhere(doc.body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'lane').length, 6);
  assert.ok(text.includes('127.0.0.1:3000'));
  assert.ok(text.includes('Open to every local program'));
  assert.ok(text.includes('192.0.2.20:7443'));
  assert.ok(text.includes('running elsewhere'));
  assert.equal(tableRows(doc).length, 6);
  // The token is not good: that is the warning, whatever its date.
  const bad = modelOf(oneProject(), '#/overview', (ui, data) => { data.listener = { ...data.listener, token: { state: 'expired', created: null, expires: null } }; });
  assert.ok(joined(draw(bad)).includes('Token expired'));
  const far = modelOf(oneProject(), '#/overview', (ui, data) => { data.listener = { ...data.listener, token: { state: 'ok', created: null, expires: new Date(NOW + 30 * 24 * 3600 * 1000).toISOString() } }; });
  assert.ok(!joined(draw(far)).includes('Token'));
  const none = modelOf(oneProject(), '#/overview', (ui, data) => { data.listener = { on: false }; data.secrets.clear(); });
  assert.ok(!joined(draw(none)).includes('Token'));
  // Overview has no summary line and no counts after its heading: they are on Targets.
  assert.ok(!text.includes('124 calls'));
  assert.ok(!text.includes('12 denied'));
  assert.ok(!/projects running/.test(text));
  assert.deepEqual(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'title')[0].childNodes.map((n) => n.textContent), ['Overview']);
  // Projects, port forwards and the listener are in the left column; the lanes and the log are in the main area.
  const area = (name) => nodesWhere(doc.body, (n) => n.getAttribute('class') === name)[0];
  assert.deepEqual(area('a-list').childNodes.map((n) => n.getAttribute('class')), ['panel projects']);
  assert.deepEqual(area('a-main').childNodes.map((n) => n.getAttribute('class')), ['panel lanes', 'panel logs']);
  assert.deepEqual(area('a-side').childNodes.map((n) => n.getAttribute('class')), ['panel forwards', 'panel listener']);
  // A project: its name, its word, a dot for each target with the tooltip `name state`, and the number of targets with its noun.
  // Two lines in a grid: the name and the count, then the dots and the word.
  const row = nodesWhere(area('a-list'), (n) => n.getAttribute('class') === 'row pc' && n.textContent.startsWith('billing'))[0];
  assert.deepEqual(row.childNodes.map((n) => n.getAttribute('class')), ['name', 'cnt', 'dots', 'word']);
  assert.equal(row.childNodes[0].getAttribute('title'), 'billing');
  assert.equal(row.childNodes[1].textContent, '3 targets');
  assert.equal(row.childNodes[3].textContent, 'running here');
  assert.deepEqual(nodesWhere(row, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'dot').map((n) => n.getAttribute('title')), ['billing-db up', 'cache down', 'invoices-api up']);
  const bare = draw(modelOf(oneProject().filter((l) => l.t !== 'forward'), '#/overview', (ui, data) => { data.listener = { on: false }; data.forwards.clear(); }));
  assert.equal(nodesWhere(bare.body, (n) => n.getAttribute('class') === 'a-side').length, 0);
  const one = draw(modelOf([...oneProject(), { ...oneProject().find((l) => l.t === 'project'), project: 'billing', targets: [{ kind: 'pg', name: 'only' }] }]));
  assert.ok(joined(one).includes('1 target') && !joined(one).includes('1 targets'));
  // The dot of a target whose line has not come has the name only.
  const early = draw(modelOf(oneProject(), '#/overview', (ui, data) => { data.targets.clear(); }));
  assert.ok(nodesWhere(early.body, (n) => n.getAttribute('title') === 'billing-db').length === 1);
});

test('the lanes of Overview share one scale that grows only in steps', () => {
  const scales = (lines) => nodesWhere(draw(modelOf(lines)).body, (n) => n.getAttribute('data-scale') !== null).map((n) => n.getAttribute('data-scale'));
  const one = (n) => [...oneProject(), { ...manyProjects().find((l) => l.t === 'counts'), minutes: [{ at: Math.floor(NOW / 60000) * 60000, allowed: n, denied: 0 }] }];
  assert.deepEqual([...new Set(scales(oneProject()))], ['5']);
  assert.deepEqual([...new Set(scales(one(6)))], ['10']);
  assert.deepEqual([...new Set(scales(one(21)))], ['50']);
  assert.deepEqual([...new Set(scales(one(51)))], ['100']);
});

// The Settings panel of the chosen target: its header (title, the Table | JSON switch, the copy button) and what it holds.
const settingsOf = (doc) => nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel settings')[0];
const pressed = (panel) => nodesWhere(panel, (n) => n.getAttribute('data-act') === 'settings-view').map((n) => [n.textContent, n.getAttribute('data-value'), n.getAttribute('aria-pressed')]);
const copyOfSettings = (panel) => nodesWhere(panel, (n) => n.getAttribute('data-what') === 'settings-json');

test('Settings: Table shows the rows as before with the switch and no copy button; JSON shows the tree as the pretty text with its legend and the copy button', () => {
  const table = settingsOf(draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db')));
  assert.deepEqual(pressed(table), [['Table', 'table', 'true'], ['JSON', 'json', 'false']]);
  assert.deepEqual(table.childNodes.map((n) => n.getAttribute('class')), ['head tools', 'row', 'row']);
  assert.deepEqual(table.childNodes[0].childNodes.map((n) => n.tagName), ['H2', 'DIV']);
  assert.equal(table.childNodes[0].childNodes[0].textContent, 'Settings');
  assert.deepEqual(table.childNodes.slice(1).map((n) => n.textContent), ['readOnlytrue', 'maxOutputKiB256']);
  assert.equal(copyOfSettings(table).length, 0);
  assert.equal(nodesWhere(table, (n) => n.getAttribute('class') === 'cmd json').length, 0);
  const tree = {
    name: 'billing-db', host: '[hidden]', readOnly: true, maxOutputKiB: 256, options: '[hidden]', auth: { tokenEnv: 'BILLING_TOKEN', headerName: '[hidden]' }, allow: ['select count(*) from invoices', 'uptime'], block: ['delete from invoices'], futureField: { host: '[hidden]' },
  };
  const json = settingsOf(draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db', (ui) => { ui.settingsView = 'json'; })));
  assert.deepEqual(pressed(json), [['Table', 'table', 'false'], ['JSON', 'json', 'true']]);
  assert.deepEqual(json.childNodes.map((n) => n.getAttribute('class')), ['head tools', 'cmd json', 'jsleg']);
  const [copy] = copyOfSettings(json);
  assert.equal(copy.getAttribute('aria-label'), 'Copy JSON');
  assert.equal(copy.getAttribute('title'), 'Copy JSON');
  assert.equal(copy.getAttribute('data-act'), 'copy');
  // The code block holds exactly the pretty text, in 2 spaces; the legend says what [hidden] is.
  const pre = nodesWhere(json, (n) => n.tagName === 'PRE')[0];
  assert.equal(pre.textContent, JSON.stringify(tree, null, 2));
  assert.equal(copyOf(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'), 'settings-json'), pre.textContent);
  const hidden = nodesWhere(pre, (n) => n.getAttribute('class') === 'hid');
  assert.equal(hidden.length, 4);
  assert.ok(hidden.every((n) => n.textContent === '"[hidden]"'));
  assert.ok(nodesWhere(pre, (n) => n.getAttribute('class') === 'k').every((n) => n.textContent.startsWith('"')));
  assert.equal(nodesWhere(pre, (n) => n.getAttribute('class') === 's').length, 5);
  assert.equal(json.childNodes[2].textContent, '"[hidden]" = not shown');
  // A target without a tree (null: no entry of the inventory), and a target that is not in the data, show the text null and no rows.
  const none = settingsOf(draw(modelOf(manyProjects(), '#/targets/billing/http/invoices-api', (ui) => { ui.settingsView = 'json'; })));
  assert.equal(nodesWhere(none, (n) => n.tagName === 'PRE')[0].textContent, 'null');
  const gone = modelOf(manyProjects(), '#/targets/billing/pg/nothing-here', (ui) => { ui.settingsView = 'json'; });
  assert.equal(nodesWhere(settingsOf(draw(gone)), (n) => n.tagName === 'PRE')[0].textContent, 'null');
  assert.equal(copyOf(gone, 'settings-json'), 'null');
  assert.equal(settingsOf(draw(modelOf(manyProjects(), '#/targets/billing/pg/nothing-here'))).childNodes.length, 1);
});

test('Targets: the list by project with the port forwards, one target with its rules, hours, settings, secrets and logs', () => {
  const doc = draw(modelOf(manyProjects(), '#/targets'));
  const text = joined(doc);
  for (const word of ['billing', 'default', 'billing-db', 'k8s-dev', 'grafana-ui', 'Forwards', 'Rules', 'Settings', 'Calls per hour', 'BILLING_DB_PASSWORD', 'readOnly', 'the billing-db target', 'select count(*) from invoices']) {
    assert.ok(text.includes(word), word);
  }
  assert.ok(text.includes('4 up'));
  // The heading carries the summary: up and down, projects, calls and denied calls of the last 24 hours (red only above 0).
  const stats = nodesWhere(doc.body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'stat').map((n) => [n.getAttribute('class'), n.textContent]);
  assert.deepEqual(stats, [['stat flag up', '4 up'], ['stat flag down', '2 down'], ['stat', '3 projects'], ['stat', '124 calls'], ['stat denied', '12 denied']]);
  const quiet = nodesWhere(draw(modelOf(noProject(), '#/targets')).body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'stat').map((n) => [n.getAttribute('class'), n.textContent]);
  assert.deepEqual(quiet, [['stat flag', '0 up'], ['stat flag', '0 down'], ['stat', '0 projects'], ['stat', '0 calls'], ['stat', '0 denied']]);
  // The left column holds the search, the list, then the rules and the settings; the main area holds the target.
  const area = (name) => nodesWhere(doc.body, (n) => (n.getAttribute('class') ?? '').split(' ').includes(name))[0];
  assert.deepEqual(area('a-side').childNodes.map((n) => n.getAttribute('class')), ['panel rules', 'panel settings', 'panel secrets']);
  assert.deepEqual(area('a-main').childNodes.map((n) => n.getAttribute('class')), ['panel target', 'panel hours', 'panel logs']);
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'side' || n.getAttribute('class') === 'detail').length, 0);
  // Of the 24 hour labels only every 6th stays, so that they fit at 375 px.
  const axis = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'axis')[0];
  const labels = axis.childNodes.map((span) => span.textContent);
  assert.equal(labels.length, 24);
  assert.deepEqual(labels.filter((l) => l !== '').length, 4);
  assert.ok(labels.filter((l) => l !== '').every((l) => Number(l) % 6 === 0));
  assert.ok(text.includes('2 down'));
  // Built-in and block rules count, the log table of the target has no kind and no name.
  const head = byTag(doc.body, 'TH').map((th) => th.textContent);
  assert.deepEqual(head.slice(-4), ['Time', 'Status', 'Duration', 'Command']);
  assert.equal(tableRows(doc).length, 1);
  // A target that is chosen by the address, a port forward, and one that is not there.
  const chosen = joined(draw(modelOf(manyProjects(), '#/targets/default/ssh/web2')));
  assert.ok(chosen.includes('default/web2'));
  const forward = joined(draw(modelOf(manyProjects(), '#/targets/billing/fwd/grafana-ui')));
  assert.ok(forward.includes('the dashboards'));
  assert.ok(forward.includes('127.0.0.1:3000'));
  assert.ok(!forward.includes('Rules'));
  assert.equal(nodesWhere(draw(modelOf(manyProjects(), '#/targets/billing/fwd/grafana-ui')).body, (n) => n.getAttribute('class') === 'a-side').length, 0);
  // Nothing in the list: no target, no main area.
  assert.equal(nodesWhere(draw(modelOf(noProject(), '#/targets')).body, (n) => n.getAttribute('class') === 'a-main').length, 0);
  const missing = joined(draw(modelOf(manyProjects(), '#/targets/billing/pg/nothing-here')));
  assert.ok(missing.includes('billing/nothing-here'));
  const gone = joined(draw(modelOf(manyProjects(), '#/targets/billing/fwd/nothing-here')));
  assert.ok(gone.includes('billing/nothing-here'));
  // A forward that is not open has no warning; a rule list that cannot be shown shows only the rules that counted.
  const closed = modelOf(manyProjects(), '#/targets/billing/fwd/grafana-ui', (ui, data) => { data.forwards.set('billing\u0000grafana-ui', { ...data.forwards.get('billing\u0000grafana-ui'), open: false }); });
  assert.ok(!joined(draw(closed)).includes('Open to every'));
  const noRules = joined(draw(modelOf(manyProjects(), '#/targets/billing/http/invoices-api')));
  assert.ok(!noRules.includes('select count(*)'));
  assert.ok(noRules.includes('built-in') || noRules.includes('Rules'));
});

test('Targets: the search finds targets by name, kind and description, and shows no group without a match', () => {
  const model = (query) => modelOf(manyProjects(), '#/targets', (ui) => { ui.search.targets = query; });
  const list = (query) => nodesWhere(draw(model(query)).body, (n) => n.tagName === 'A' && (n.getAttribute('class') ?? '').startsWith('item')).map((n) => n.textContent);
  assert.equal(list('').length, 7);
  assert.deepEqual(list('K8S').map((t) => t.slice(0, 7)), ['k8s-dev']);
  assert.equal(list('billing/').length, 4);
  assert.equal(list('fwd').length, 1);
  assert.equal(list('the web2 target').length, 1);
  assert.deepEqual(list('.*'), []);
  assert.deepEqual(list('('), []);
  assert.ok(!joined(draw(model('.*'))).includes('Forwards'));
  // A target line that has not come yet still has its place in the list.
  const early = modelOf(manyProjects(), '#/targets', (ui, data) => { data.targets.delete('default\u0000ssh\u0000web1'); });
  assert.equal(nodesWhere(draw(early).body, (n) => (n.getAttribute('class') ?? '').startsWith('item')).length, 7);
  assert.deepEqual(list('web1').length, 1);
});

test('Logs: the table, the filters, the chart of minutes, and the pages in place of Older', () => {
  const doc = draw(modelOf(manyProjects(), '#/logs'));
  const text = joined(doc);
  assert.ok(text.includes('Calls per minute'));
  assert.ok(!text.includes('Older'));
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'older').length, 0);
  // No counts after the heading.
  assert.deepEqual(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'title')[0].childNodes.map((n) => n.textContent), ['Logs']);
  // The pages: previous (off on page 1), the dropdown Page 1, next (on: older lines may come), and the range.
  const foot = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'foot')[0];
  const [prev, , next] = nodesWhere(foot, (n) => n.tagName === 'BUTTON');
  assert.deepEqual([prev.getAttribute('data-act'), prev.getAttribute('aria-label'), prev.getAttribute('disabled')], ['prev', 'Previous page', '']);
  assert.deepEqual([next.getAttribute('data-act'), next.getAttribute('aria-label'), next.getAttribute('disabled')], ['next', 'Next page', null]);
  assert.equal(nodesWhere(foot, (n) => n.getAttribute('data-act') === 'dropdown')[0].textContent, 'Page 1');
  assert.equal(nodesWhere(foot, (n) => n.getAttribute('class') === 'range')[0].textContent, '1–6 of 6');
  // No older line to read: next is off too, and an empty table says 0 of 0.
  const none = nodesWhere(draw(modelOf(noProject(), '#/logs')).body, (n) => n.getAttribute('class') === 'foot')[0];
  assert.deepEqual(nodesWhere(none, (n) => n.tagName === 'BUTTON').slice(0, 3).map((n) => n.getAttribute('disabled')), ['', null, '']);
  assert.equal(nodesWhere(none, (n) => n.getAttribute('class') === 'range')[0].textContent, '0 of 0');
  // The chart follows the project and name filters.
  const scale = (change) => nodesWhere(draw(modelOf(manyProjects(), '#/logs', change)).body, (n) => n.getAttribute('data-scale') !== null).map((n) => n.getAttribute('data-scale'));
  assert.deepEqual(scale(() => {}), ['20']);
  assert.deepEqual(scale((ui) => { ui.filters.project = 'shop'; }), ['5']);
  assert.deepEqual(scale((ui) => { ui.filters.name = 'billing/billing-db'; }), ['5']);
});

test('the three log tables are the same: the same cells for the same rows, only the columns shown differ', () => {
  const lines = manyProjects();
  const overview = tableRows(draw(modelOf(lines, '#/overview')));
  const logsScreen = tableRows(draw(modelOf(lines, '#/logs')));
  assert.deepEqual(overview, logsScreen);
  assert.ok(overview.every((cells) => cells.length === 6));
  const target = tableRows(draw(modelOf(lines, '#/targets/billing/pg/billing-db')));
  const row = overview.find((cells) => cells[2] === 'billing/billing-db');
  assert.deepEqual(target, [[row[0], row[3], row[4], row[5]]]);
  // The cells are the finished cells of the log line, which state.js made with logFields: time, kind, name, status,
  // duration, command, in that order, and only the status has a colour.
  const model = modelOf(lines, '#/logs');
  const first = model.data.rows[0];
  assert.deepEqual(overview[0], [first.time, first.kind, first.name, first.status, first.duration, first.command]);
  const classes = nodesWhere(draw(model).body, (n) => n.tagName === 'TD').map((td) => td.getAttribute('class'));
  assert.ok(classes.some((cls) => cls === 'status green'));
  assert.ok(classes.some((cls) => cls === 'status yellow') || classes.some((cls) => cls === 'status red'));
  assert.ok(classes.filter((cls) => cls.startsWith('status')).length === 6);
  assert.ok(classes.every((cls) => !/ (green|yellow|red)$/.test(cls) || cls.startsWith('status')));
});

test('a row that has no colour has the status without one', () => {
  const rows = [logOf('billing', { event: 'list' }, '1:1:1')];
  assert.equal(rows[0].color, null);
  const doc = draw(modelOf([...oneProject(), ...rows], '#/logs'));
  assert.ok(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'status').length >= 1);
});

test('the search is a search for plain text: .*, ( and [ are only signs, and nothing throws', () => {
  const lines = [
    ...oneProject(),
    logOf('billing', call({ command: 'grep -E "a.*b(" file[1]' }), '1:1:900', 100),
    logOf('billing', call({ command: 'ls [abc] (x)' }), '1:1:901', 200),
  ];
  const find = (query) => shownRows(modelOf(lines).data.rows, { search: { logs: query }, filters: { project: '', name: '', status: '' } }).map((row) => row.command);
  assert.deepEqual(find('.*'), ['grep -E "a.*b(" file[1]']);
  assert.deepEqual(find('('), ['grep -E "a.*b(" file[1]', 'ls [abc] (x)']);
  assert.deepEqual(find('['), ['grep -E "a.*b(" file[1]', 'ls [abc] (x)', 'reboot  [not on allowlist]']);
  assert.deepEqual(find('[abc]'), ['ls [abc] (x)']);
  assert.deepEqual(find('a.b'), []);
  assert.equal(find('').length, 6);
  assert.deepEqual(find('UPTIME').length, 0);
  assert.deepEqual(find('TTL'), ['ttl session:88']);
  assert.deepEqual(find('\\'), []);
});

test('each filter: project, name and status, each alone and together, and Clear in the model', () => {
  const lines = manyProjects();
  const rows = (filters, search = '') => shownRows(modelOf(lines).data.rows, { search: { logs: search }, filters: { project: '', name: '', status: '', ...filters } });
  assert.equal(rows({}).length, 6);
  assert.equal(rows({ project: 'default' }).length, 2);
  assert.equal(rows({ project: 'shop' }).length, 0);
  assert.equal(rows({ name: 'billing/billing-db' }).length, 1);
  assert.equal(rows({ status: 'DENIED' }).length, 1);
  assert.equal(rows({ status: 'ok' }).length, 3);
  assert.equal(rows({ project: 'billing', status: 'ok' }).length, 2);
  assert.equal(rows({ project: 'billing', status: 'ok' }, 'ttl').length, 1);
  // The choices of the filters are the values the rows have.
  const choices = (field) => {
    const doc = draw(modelOf(lines, '#/logs', (ui) => { ui.menu = menuOn(field, 0); }));
    return nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'option').map((o) => o.textContent);
  };
  assert.deepEqual(choices('project'), ['Project', 'billing', 'default', 'shop']);
  assert.ok(choices('status').includes('DENIED'));
  assert.equal(choices('name')[0], 'Name');
});

test('the table says when a line has a colour only in its status, and a started line shows no duration', () => {
  const started = logOf('billing', { event: 'call_start', kind: 'ssh', target: 'web1', command: 'sleep 5', tool: 'ssh_exec' }, '1:1:777', 50);
  const rows = tableRows(draw(modelOf([...oneProject(), started], '#/overview')));
  assert.deepEqual(rows[0], [started.time, 'ssh', 'billing/web1', 'STARTED', '', 'sleep 5']);
});

test('HTML, right-to-left marks and 2,000 characters in a command, a name and a reason are only text', () => {
  const evil = '<img src=x onerror=alert(1)>‮‏</td></tr><script>alert(1)</script>';
  const long = `${evil}${'x'.repeat(2000)}`;
  const entry = call({
    kind: 'ssh', target: 'web1', command: long, decision: 'refused', short: 'not on allowlist', reason: long, from: long,
  });
  const lines = [
    ...oneProject(),
    logOf('billing', entry, '1:1:950', 50),
    { ...logOf('billing', call(), '1:1:951', 60), name: long, command: long, kind: evil },
    { ...manyProjects().find((l) => l.t === 'target'), name: evil, description: long, fields: [{ name: evil, value: long }], rules: { allow: [long], block: [evil] } },
    { ...manyProjects().find((l) => l.t === 'secrets'), items: [{ name: evil, source: 'env', since: evil, state: 'set', usedBy: [{ kind: evil, name: long }] }] },
  ];
  for (const hash of SCREENS) {
    const doc = draw(modelOf(lines, hash, (ui, data) => {
      ui.selected = 'billing 1:1:950';
      ui.record = { ...recordOf('billing', '1:1:950', entry), command: long, detail: { reason: long, from: long, rule: long, review: { certainty: evil, reason: long } } };
      ui.secret = `billing\u0000${evil}`;
    }));
    assert.ok([...tagsOf(doc.body)].every((tag) => KNOWN_TAGS.has(tag)), hash);
    assert.ok(nodesWhere(doc.body, (n) => n.tagName === 'SCRIPT' || n.tagName === 'IMG').length === 0, hash);
    // The popup is the page's own, not one screen's: the record is in it whole, whatever screen stands behind it.
    assert.ok(joined(doc).includes(long), hash);
  }
  const doc = draw(modelOf(lines, '#/logs', (ui) => { ui.record = recordOf('billing', '1:1:950', entry); }));
  const cell = nodesWhere(doc.body, (n) => n.tagName === 'TD' && n.textContent === long)[0];
  assert.ok(cell.textContent.includes('<img src=x onerror=alert(1)>‮'));
  assert.equal(cell.childNodes.length, 0);
  const rows = tableRows(doc);
  assert.ok(rows.every((cells) => cells.length === 6));
});

test('Copy JSON is off until the whole record has come, so it never copies the cut row of the table', () => {
  const record = recordOf('billing', '1:1:100', call());
  const jsonButton = (doc) => nodesWhere(doc.body, (n) => n.getAttribute('data-what') === 'json')[0];
  const cells = draw(modelOf(oneProject(), '#/logs', (ui) => { ui.selected = 'billing 1:1:100'; }));
  assert.equal(jsonButton(cells).getAttribute('disabled'), '');
  const whole = draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = record; ui.selected = 'billing 1:1:100'; }));
  assert.equal(jsonButton(whole).getAttribute('disabled'), null);
});

test('one record: its command, rule, size, reason, reviewer and from, the copy buttons and the popup', () => {
  const entry = call({
    rule: 'review', review: { certainty: 'sure', reason: 'shows usage numbers only' }, from: 'this machine', stdoutBytes: 380, stderrBytes: 8,
  });
  const record = recordOf('billing', '1:1:100', entry);
  const model = modelOf(oneProject(), '#/logs', (ui) => { ui.record = record; ui.selected = 'billing 1:1:100'; });
  const doc = draw(model);
  const text = joined(doc);
  for (const word of ['Rule', 'review', 'From', 'this machine', 'Reviewer', 'sure: shows usage numbers only', 'Size', 'out 380B, err 8B', 'uptime']) assert.ok(text.includes(word), word);
  assert.ok(!text.includes('Reason'));
  // The popup is a dialog: head (status, duration, time, close), kind and name, the dark block with the command only, the rows.
  const [dialog] = nodesWhere(doc.body, (n) => n.tagName === 'DIALOG');
  assert.deepEqual([dialog.getAttribute('class'), dialog.getAttribute('data-popup'), dialog.getAttribute('data-act'), dialog.getAttribute('aria-labelledby')], ['popup', '', 'backdrop', 'popup-title']);
  assert.equal(dialog.parentNode, doc.body);
  assert.deepEqual(dialog.childNodes.map((n) => n.getAttribute('class')), ['popup-head', 'popup-body']);
  const head = dialog.childNodes[0];
  assert.deepEqual(head.childNodes.slice(0, 3).map((n) => n.textContent), ['ok', '0.3s', record.time]);
  const close = head.childNodes[3];
  assert.deepEqual([close.getAttribute('data-act'), close.getAttribute('aria-label'), close.getAttribute('title'), close.textContent, byTag(close, 'svg').length], ['close', 'Close', 'Close', '', 1]);
  const title = byTag(dialog, 'H2')[0];
  assert.equal(title.getAttribute('id'), 'popup-title');
  assert.equal(title.textContent, 'sshbilling/web1');
  assert.equal(byTag(dialog, 'PRE').map((n) => n.textContent).join(), 'uptime');
  const block = nodesWhere(dialog, (n) => n.getAttribute('class') === 'cmd')[0];
  assert.equal(block.textContent, 'uptime');
  assert.deepEqual(nodesWhere(dialog, (n) => n.getAttribute('class') === 'row').map((n) => n.textContent), ['Rulereview', 'Sizeout 380B, err 8B', 'Reviewersure: shows usage numbers only', 'Fromthis machine']);
  // The copy buttons are icons with a name and a tooltip, and no text; the second has the braces.
  const buttons = nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'copy' && n.getAttribute('class').includes('iconbutton'));
  assert.deepEqual(buttons.map((b) => [b.getAttribute('data-what'), b.getAttribute('aria-label'), b.getAttribute('title'), b.textContent]),
    [['command', 'Copy what is shown', 'Copy what is shown', ''], ['json', 'Copy JSON', 'Copy JSON', 'JSON']]);
  assert.ok(buttons.every((b) => byTag(b, 'svg').length === 1));
  assert.deepEqual(buttons.map((b) => byTag(b, 'svg')[0].getAttribute('class')), ['icon i-copy', 'icon i-braces']);
  // The record with a reason (refused): the Reason row, and no size.
  const refused = recordOf('billing', '1:1:100', call({ decision: 'refused', short: 'not on allowlist', reason: 'a long reason' }));
  const plain = joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = refused; ui.selected = 'billing 1:1:100'; })));
  assert.ok(plain.includes('Reason'));
  assert.ok(!plain.includes('Size'));
  // The bare command only: the rule text, the sizes and the reviewer never stand in the dark block.
  assert.equal(record.command, 'uptime');
  const bare = { ...recordOf('billing', '1:1:100', call()), detail: {} };
  const none = joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = bare; ui.selected = 'billing 1:1:100'; })));
  assert.ok(!none.includes('Rule'));
  const half = { ...bare, detail: { stderrBytes: 5 } };
  assert.ok(joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = half; ui.selected = 'billing 1:1:100'; }))).includes('out 0B, err 5B'));
  const half2 = { ...bare, detail: { stdoutBytes: 7 } };
  assert.ok(joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = half2; ui.selected = 'billing 1:1:100'; }))).includes('out 7B, err 0B'));
  const selected = nodesWhere(draw(model).body, (n) => n.getAttribute('class') === 'sel');
  assert.equal(selected.length, 1);
  assert.equal(copyOf(model, 'command'), record.command);
  assert.deepEqual(JSON.parse(copyOf(model, 'json')), record);
  const copied = modelOf(oneProject(), '#/logs', (ui) => { ui.record = record; ui.selected = 'billing 1:1:100'; ui.copied = 'command'; });
  assert.ok(joined(draw(copied)).includes('✓'));
  // Nothing open: the dialog is there and empty.
  const closed = nodesWhere(draw(modelOf(oneProject(), '#/logs')).body, (n) => n.tagName === 'DIALOG')[0];
  assert.deepEqual([closed.childNodes.length, closed.getAttribute('open')], [0, null]);
});

test('the rows of the table and the older lines on the screen of a target are those of that target; with no target there are none', () => {
  const lines = [...manyProjects(), logOf('billing', call({ kind: 'pg', tool: 'psql', target: 'billing-db', command: 'select 1' }), '1:0:5', 99_000)];
  const model = modelOf(lines, '#/targets/billing/pg/billing-db');
  assert.deepEqual(rowsHeld(model).map((row) => row.target), ['billing-db', 'billing-db']);
  assert.equal(olderOf(model).project, 'billing');
  assert.equal(olderOf(model).at, '1:0:5');
  // Nothing is chosen (no target in the list): no rows, and the oldest row of all is where older lines are read before.
  const empty = modelOf(noProject(), '#/targets');
  assert.deepEqual(rowsHeld(empty), []);
  assert.equal(olderOf(empty), null);
  assert.equal(rowsHeld(modelOf(manyProjects(), '#/logs')).length, 6);
});

test('Older reads before the oldest row of the project that is chosen, and not when that project has none', () => {
  const model = modelOf(manyProjects());
  assert.deepEqual(olderOf(model), { project: 'billing', at: '1:1:400' });
  const chosen = modelOf(manyProjects(), '#/logs', (ui) => { ui.filters.project = 'default'; });
  assert.deepEqual(olderOf(chosen), { project: 'default', at: '1:2:100' });
  addOlder(chosen.data, 'default', []);
  assert.equal(olderOf(chosen), null);
  assert.equal(olderOf(modelOf(noProject())), null);
});

test('Secrets: a row for each secret and each remembered name, found by name, target, project and source, never by value', () => {
  const model = (change) => modelOf(manyProjects(), '#/secrets', change);
  const rows = secretRows(model().data);
  assert.deepEqual(rows.map((r) => r.name), ['BILLING_DB_PASSWORD', 'CACHE_PASSWORD', 'INVOICES_API_KEY', 'CRM_DB_PASSWORD', 'OLD_API_TOKEN']);
  assert.equal(rows[3].state, null);
  assert.equal(rows[4].state, 'not used');
  const find = (query, filters = {}) => shownSecrets(rows, { search: { secrets: query }, secretFilters: { state: '', project: '', ...filters } }).map((r) => r.name);
  assert.deepEqual(find('billing_db'), ['BILLING_DB_PASSWORD']);
  assert.deepEqual(find('cache').length, 1);
  assert.deepEqual(find('invoices-api'), ['INVOICES_API_KEY']);
  assert.deepEqual(find('default'), ['CRM_DB_PASSWORD']);
  assert.deepEqual(find('variable'), []);
  assert.deepEqual(find('question'), ['CACHE_PASSWORD']);
  assert.deepEqual(find('typed'), ['CACHE_PASSWORD']);
  assert.deepEqual(find('store'), ['BILLING_DB_PASSWORD', 'OLD_API_TOKEN']);
  assert.deepEqual(find('.*'), []);
  assert.deepEqual(find('', { state: 'missing' }), ['INVOICES_API_KEY']);
  assert.deepEqual(find('', { project: 'default' }), ['CRM_DB_PASSWORD']);
  assert.deepEqual(find('', { state: 'set', project: 'billing' }), ['BILLING_DB_PASSWORD', 'CACHE_PASSWORD']);
  const text = joined(draw(model()));
  assert.ok(text.includes('1 missing'));
  assert.ok(text.includes('5 secrets'));
  assert.ok(!text.includes('1 not used'));
  assert.deepEqual(nodesWhere(draw(model()).body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'stat').map((n) => [n.getAttribute('class'), n.textContent]), [['stat', '5 secrets'], ['stat denied', '1 missing']]);
  const few = draw(modelOf(oneProject(), '#/secrets', (ui, data) => { data.remembered = null; data.secrets.get('billing').items.splice(1); }));
  assert.deepEqual(nodesWhere(few.body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'stat').map((n) => n.textContent), ['1 secret']);
  assert.ok(text.includes('not known here'));
  assert.ok(text.includes('billing/billing-db'));
  assert.ok(text.includes('variable') === false);
  assert.ok(text.includes('question'));
  const none = joined(draw(modelOf(manyProjects(), '#/secrets', (ui, data) => { data.remembered = null; data.secrets.delete('default'); })));
  assert.ok(!none.includes('not known here'));
});

test('Pretty: the toggle shows only when the command changes; the block shows the pretty text or the raw one, and Copy copies what is shown', () => {
  const sql = 'select a, b from t where a = 1 and b = 2 order by a';
  const record = recordOf('billing', '1:1:100', call({ tool: 'postgres_query', kind: 'pg', target: 'billing-db', query: sql }));
  const open = (extra, rec = record) => modelOf(oneProject(), '#/logs', (ui) => { ui.record = rec; ui.selected = 'billing 1:1:100'; Object.assign(ui, extra); });
  const toggleOf = (doc) => nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'pretty');
  const pretty = prettyOf(sql, 'pg');
  assert.ok(pretty.changed && pretty.text !== sql);
  // On by default: the pretty text, the toggle is pressed, and both buttons are in one column at the right of the block.
  const on = open({ pretty: true });
  const doc = draw(on);
  const [toggle] = toggleOf(doc);
  assert.deepEqual([toggle.getAttribute('aria-pressed'), toggle.getAttribute('aria-label'), toggle.getAttribute('title'), toggle.textContent, byTag(toggle, 'svg')[0].getAttribute('class')],
    ['true', 'Pretty format', 'Pretty format', '', 'icon i-lines']);
  assert.ok(toggle.getAttribute('class').includes('iconbutton'));
  const [block] = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'cmd');
  assert.equal(byTag(block, 'PRE')[0].textContent, pretty.text);
  const [tools] = nodesWhere(block, (n) => n.getAttribute('class') === 'cmd-tools');
  assert.deepEqual(tools.childNodes.map((n) => n.getAttribute('data-act')), ['pretty', 'copy']);
  assert.equal(copyOf(on, 'command'), pretty.text);
  assert.deepEqual(JSON.parse(copyOf(on, 'json')), record);
  // Off: the command as it was run, the toggle is not pressed, Copy copies the raw text, JSON is the same.
  const off = open({ pretty: false });
  assert.equal(toggleOf(draw(off))[0].getAttribute('aria-pressed'), 'false');
  assert.equal(byTag(nodesWhere(draw(off).body, (n) => n.getAttribute('class') === 'cmd')[0], 'PRE')[0].textContent, sql);
  assert.equal(copyOf(off, 'command'), sql);
  assert.deepEqual(JSON.parse(copyOf(off, 'json')), record);
  // A command that has nothing to change (a kind with no layout, or text that is laid out already): no toggle, the same text.
  for (const [kind, command] of [['ssh', 'uptime'], ['pg', 'select 1']]) {
    const plain = open({ pretty: true }, recordOf('billing', '1:1:100', call(kind === 'pg' ? { tool: 'postgres_query', kind, query: command } : { kind, command })));
    assert.equal(prettyOf(command, kind).changed, false);
    assert.equal(toggleOf(draw(plain)).length, 0);
    assert.equal(copyOf(plain, 'command'), command);
  }
});

test('Secrets: one secret opened shows its source chain and the commands to copy; a secret that no target uses has no reconnect', () => {
  const open = (key) => modelOf(manyProjects(), '#/secrets', (ui) => { ui.secret = key; });
  const text = joined(draw(open('billing\u0000BILLING_DB_PASSWORD')));
  for (const word of ['Set', 'Reconnect', 'Forget', 'ksproxy secrets set BILLING_DB_PASSWORD', 'ksproxy reconnect --project billing billing-db', 'ksproxy secrets forget BILLING_DB_PASSWORD', 'variable', 'command', 'store', 'question']) assert.ok(text.includes(word), word);
  const old = joined(draw(open('\u0000OLD_API_TOKEN')));
  assert.ok(!old.includes('Reconnect'));
  assert.ok(old.includes('ksproxy secrets forget OLD_API_TOKEN'));
  const unknown = joined(draw(open('default\u0000CRM_DB_PASSWORD')));
  assert.ok(unknown.includes('ksproxy reconnect web1'));
  assert.ok(unknown.includes('not known here'));
  assert.ok(!joined(draw(open('nothing'))).includes('Forget'));
  const model = open('default\u0000CRM_DB_PASSWORD');
  assert.equal(copyOf(model, 'secret:set'), 'ksproxy secrets set CRM_DB_PASSWORD');
  assert.equal(copyOf(model, 'secret:reconnect'), 'ksproxy reconnect web1');
  assert.deepEqual(secretCommands({ name: 'X', uses: [] }), { set: 'ksproxy secrets set X', reconnect: null, forget: 'ksproxy secrets forget X' });
});

test('Agents: program, machine and projects choose the text; warnings for the other machine; the network table', () => {
  const choose = (agent) => modelOf(manyProjects(), '#/agents', (ui) => { Object.assign(ui.agent, agent); });
  assert.equal(agentOf(choose({})).text, 'claude mcp add -s user ksproxy -- ksproxy mcp --all-projects');
  assert.equal(agentOf(choose({ project: 'billing' })).text, 'claude mcp add ksproxy -- ksproxy mcp --project billing');
  assert.equal(agentOf(choose({ program: 'json', project: 'default' })).text, JSON.stringify({ mcpServers: { ksproxy: { command: 'ksproxy', args: ['mcp'] } } }, null, 2));
  assert.deepEqual(agentOf(choose({})).warnings, []);
  const other = agentOf(choose({ machine: 'other', project: 'billing' }));
  assert.equal(other.text, 'claude mcp add --transport http ksproxy-billing http://192.0.2.20:7443/p/billing/mcp --header "Authorization: Bearer TOKEN"');
  assert.deepEqual(other.warnings, ['Not encrypted', 'Token needed']);
  const all = agentOf(choose({ machine: 'other' }));
  assert.equal(all.text.split('\n\n').length, 3);
  const tls = modelOf(manyProjects(), '#/agents', (ui, data) => { ui.agent.machine = 'other'; data.listener = { ...data.listener, tls: true }; });
  assert.deepEqual(agentOf(tls).warnings, ['Token needed']);
  const off = modelOf(manyProjects(), '#/agents', (ui, data) => { ui.agent.machine = 'other'; data.listener = { on: false }; });
  assert.deepEqual(agentOf(off), { text: '', warnings: ['billing not listening', 'default not listening', 'shop not listening'] });
  const empty = modelOf(noProject(), '#/agents');
  assert.deepEqual(agentOf(empty), { text: '', warnings: [] });
  const doc = draw(choose({}));
  const text = joined(doc);
  for (const word of ['Program', 'Machine', 'Projects', 'Claude Code', 'JSON', 'This', 'Other', 'All', 'Check', 'Network', 'From', 'Last', 'connected', 'not connected', 'wrong token', 'never', '192.0.2.31', 'claude-code 2.1']) assert.ok(text.includes(word), word);
  const pressed = nodesWhere(doc.body, (n) => n.getAttribute('aria-pressed') === 'true').map((n) => n.textContent);
  assert.deepEqual(pressed, ['Claude Code', 'This', 'All']);
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('data-what') === 'agent')[0].getAttribute('aria-label'), 'Copy');
  const wrong = nodesWhere(doc.body, (n) => n.tagName === 'TD' && n.getAttribute('title') === '3');
  assert.equal(wrong.length, 1);
  const noListener = joined(draw(modelOf(oneProject(), '#/agents', (ui, data) => { data.listener = { on: false }; })));
  assert.ok(!noListener.includes('Network'));
});

test('a message of the stream is shown above the screen', () => {
  for (const [key, text] of [['ended', 'Start has ended. Run it again and open its new address.'], ['lost', 'No connection to the page. Trying again.'], ['tabs', 'too many tabs'], ['key', 'Key needed']]) {
    const doc = draw(modelOf(noProject(), '#/overview', (ui) => { ui.message = key; }));
    assert.ok(joined(doc).includes(text), key);
    assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('role') === 'status')[0].textContent, text);
  }
});

test('routes: the address of each screen and of one target, a bad escape, and anything else is Overview', () => {
  assert.deepEqual(routeOf('#/logs'), { screen: 'logs', project: null, kind: null, name: null });
  assert.deepEqual(routeOf(''), { screen: 'overview', project: null, kind: null, name: null });
  assert.deepEqual(routeOf('#/nothing'), { screen: 'overview', project: null, kind: null, name: null });
  assert.deepEqual(routeOf('#/targets/a%20b/pg/x'), { screen: 'targets', project: 'a b', kind: 'pg', name: 'x' });
  assert.deepEqual(routeOf('#/targets/a/pg'), { screen: 'targets', project: null, kind: null, name: null });
  assert.equal(routeOf('#/targets/%E0%A4%A/pg/x').project, '%E0%A4%A');
  assert.equal(hashOf(routeOf('#/targets/a%20b/pg/x')), '#/targets/a%20b/pg/x');
  assert.equal(hashOf({ screen: 'logs', name: null }), '#/logs');
});

test('clock gives hours and minutes of this machine, and a text that is no time stays as it is', () => {
  const d = new Date(2026, 11, 15, 9, 5, 0);
  assert.equal(clock(d.toISOString()), '09:05');
  assert.equal(clock('not a time'), 'not a time');
  assert.equal(clock(null), null);
  assert.equal(logFields({ ts: d.toISOString(), event: 'list' }).time.slice(0, 5), '09:05');
});

test('lines that have not come yet: a project without its line, a target without its line, a port that is closed', () => {
  const lines = [
    ...oneProject().filter((l) => l.t !== 'target' && l.t !== 'projects'),
    { t: 'projects', names: ['billing', 'later'], problem: false },
  ];
  for (const hash of ['#/overview', '#/targets']) {
    const text = joined(draw(modelOf(lines, hash)));
    assert.ok(text.includes('billing'));
  }
  const closed = modelOf(oneProject(), '#/overview', (ui, data) => { data.forwards.set('billing\u0000grafana-ui', { ...data.forwards.get('billing\u0000grafana-ui'), open: false }); });
  assert.ok(!joined(draw(closed)).includes('Open to every local program'));
});

test('the button of the table says Pause, or Resume with the number of lines that wait', () => {
  const button = (change) => nodesWhere(draw(modelOf(oneProject(), '#/logs', change)).body, (n) => n.getAttribute('data-act') === 'pause')[0];
  const label = (change) => [button(change).getAttribute('aria-label'), button(change).getAttribute('title'), button(change).textContent];
  assert.deepEqual(label(() => {}), ['Pause', 'Pause', '']);
  assert.deepEqual(label((ui, data) => { data.paused = true; }), ['Resume, 0', 'Resume, 0', '0']);
  assert.deepEqual(label((ui, data) => { data.pending = 12; }), ['Resume, 12', 'Resume, 12', '12']);
  // Pause bars while it runs, a play icon while it waits.
  const shape = (change) => byTag(button(change), 'svg')[0].getAttribute('class');
  assert.equal(shape(() => {}), 'icon i-pause');
  assert.equal(shape((ui, data) => { data.pending = 1; }), 'icon i-play');
});

test('the text of Agents is what the copy button copies', () => {
  const model = modelOf(manyProjects(), '#/agents');
  assert.equal(copyOf(model, 'agent'), 'claude mcp add -s user ksproxy -- ksproxy mcp --all-projects');
});

test('Agents draws the warnings of the other machine', () => {
  const text = joined(draw(modelOf(manyProjects(), '#/agents', (ui) => { ui.agent.machine = 'other'; })));
  assert.ok(text.includes('Not encrypted'));
  assert.ok(text.includes('Token needed'));
});

test('the lane shows the dot with its state as a title and no word; Overview has no line that counts the projects', () => {
  const doc = draw(modelOf(manyProjects()));
  assert.ok(!joined(doc).includes('projects running'));
  assert.ok(!joined(draw(modelOf([]))).includes('projects running'));
  const lane = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'lane')[0];
  assert.ok(!['up', 'down'].includes(lane.childNodes[0].textContent));
  assert.equal(lane.childNodes[0].textContent, '');
  assert.ok(['up', 'down', null].includes(lane.childNodes[0].getAttribute('title')));
  assert.ok(nodesWhere(doc.body, (n) => n.getAttribute('title') === 'down').length >= 1);
});

test('the needs-him boxes have unique keys even when two texts are the same', () => {
  const lines = [...oneProject().filter((l) => l.t !== 'secrets'), { ...oneProject().find((l) => l.t === 'secrets'), items: [
    { name: 'SAME', source: null, since: null, state: 'missing', usedBy: [] }, { name: 'SAME', source: null, since: null, state: 'missing', usedBy: [] }] }];
  const doc = draw(modelOf(lines));
  const same = nodesWhere(doc.body, (n) => n.tagName === 'A' && n.textContent === 'SAME missing');
  assert.equal(same.length, 2);
});

test('Agents: the file and the folder come from the choice; Check shows nothing, list_targets, then LIST with the time', () => {
  const text = (change) => joined(draw(modelOf(manyProjects(), '#/agents', change)));
  const all = text(() => {});
  assert.ok(all.includes('File') && all.includes('~/.claude.json') && all.includes('Folder') && all.includes('any'));
  assert.ok(text((ui) => { ui.agent.project = 'billing'; }).includes('where it runs'));
  const json = text((ui) => { ui.agent.program = 'json'; });
  assert.ok(json.includes("your agent's own file") && !json.includes('Folder'));
  const slot = (change) => nodesWhere(draw(modelOf(manyProjects(), '#/agents', change)).body, (n) => n.getAttribute('role') === 'status' && (n.getAttribute('class') ?? '').startsWith('seen'))[0];
  const seen = (change) => slot(change).textContent;
  assert.equal(seen(() => {}), '');
  // (The times are near NOW: the press counts 60 s from now of the model, so a press at 5 ms would be long past.)
  const t0 = NOW - 30000;
  assert.equal(seen((ui) => { ui.check = t0 + 5; }), 'Waiting for list_targets from the agent…');
  assert.equal(slot((ui) => { ui.check = t0 + 5; }).getAttribute('class'), 'seen');
  const list = (project, ms, time) => ({ ...manyProjects().find((l) => l.t === 'log'), project, status: 'LIST', ms, time, at: `1:9:${ms}` });
  const lists = (data) => { for (const l of [list('billing', t0 + 10, '10:00:10'), list('default', t0 + 20, '10:00:20')]) data.lists.set(l.project, { ms: l.ms, time: l.time }); };
  assert.equal(seen((ui, data) => { ui.check = t0 + 5; lists(data); }), 'Seen: LIST 10:00:20');
  assert.equal(slot((ui, data) => { ui.check = t0 + 5; lists(data); }).getAttribute('class'), 'seen ok');
  assert.equal(seen((ui, data) => { ui.check = t0 + 15; ui.agent.project = 'billing'; lists(data); }), 'Waiting for list_targets from the agent…');
  assert.equal(seen((ui, data) => { ui.check = t0 + 5; ui.agent.project = 'billing'; lists(data); }), 'Seen: LIST 10:00:10');
  // The hint under the button, the Not seen after 60 s with a new hint and the label Check again, and Seen at any time.
  const panelOf = (change) => nodesWhere(draw(modelOf(manyProjects(), '#/agents', change)).body, (n) => n.getAttribute('class') === 'panel agent')[0];
  const hint = (change) => nodesWhere(panelOf(change), (n) => n.getAttribute('class') === 'hint').map((n) => n.textContent);
  const button = (change) => nodesWhere(panelOf(change), (n) => n.getAttribute('data-act') === 'check')[0].textContent;
  assert.deepEqual(hint(() => {}), []);
  assert.equal(button(() => {}), 'Check');
  assert.deepEqual(hint((ui) => { ui.check = NOW - 1; }), ['Ask your agent to list its ksproxy targets. A new server shows up after the agent restarts.']);
  assert.equal(button((ui) => { ui.check = NOW - 1; }), 'Check');
  assert.deepEqual(hint((ui) => { ui.check = NOW - 59999; }).length, 1);
  assert.equal(seen((ui) => { ui.check = NOW - 59999; }), 'Waiting for list_targets from the agent…');
  assert.equal(seen((ui) => { ui.check = NOW - 60000; }), 'Not seen.');
  assert.equal(slot((ui) => { ui.check = NOW - 60000; }).getAttribute('class'), 'seen');
  assert.deepEqual(hint((ui) => { ui.check = NOW - 60000; }), ["Is ksproxy in the agent's MCP list? Was the agent restarted? Is this start running the project?"]);
  assert.equal(button((ui) => { ui.check = NOW - 60000; }), 'Check again');
  // A LIST line that comes late still turns it green, with no hint, and the button says Check again no more.
  const late = (ui, data) => { ui.check = NOW - 90000; data.lists.set('default', { ms: NOW - 1000, time: '10:00:20' }); };
  assert.equal(seen(late), 'Seen: LIST 10:00:20');
  assert.deepEqual(hint(late), []);
  assert.equal(button(late), 'Check');
  // A LIST line from before the press does not count, in the 60 s or after.
  assert.equal(seen((ui, data) => { ui.check = NOW - 90000; data.lists.set('default', { ms: NOW - 100000, time: '09:00:00' }); }), 'Not seen.');
  // Check is an icon with its word; the result stands at the right of the buttons, in the tools group after File and Folder.
  const acts = nodesWhere(draw(modelOf(manyProjects(), '#/agents')).body, (n) => n.getAttribute('class') === 'acts')[0];
  const check = nodesWhere(acts, (n) => n.getAttribute('data-act') === 'check')[0];
  assert.equal(check.textContent, 'Check');
  assert.equal(byTag(check, 'svg')[0].getAttribute('class'), 'icon i-check');
  assert.deepEqual(acts.childNodes.map((n) => n.getAttribute('class')), ['fact', 'fact', 'tools']);
  const tools = acts.childNodes[2];
  assert.deepEqual(tools.childNodes.map((n) => n.tagName), ['BUTTON', 'BUTTON', 'SPAN']);
});

test('a listener without an address shows no text and a warning, and does not throw', () => {
  const model = modelOf(manyProjects(), '#/agents', (ui, data) => { ui.agent.machine = 'other'; data.listener = { ...data.listener, addresses: [] }; });
  assert.deepEqual(agentOf(model).text, '');
  assert.ok(agentOf(model).warnings[0].endsWith('not listening'));
  assert.ok(joined(draw(model)).includes('not listening'));
});

test('log rows and secret rows can be focused', () => {
  const rows = nodesWhere(draw(modelOf(manyProjects(), '#/logs')).body, (n) => n.getAttribute('data-act') === 'row');
  assert.ok(rows.every((r) => r.getAttribute('tabindex') === '0'));
});

test('Agents: Full paths is a switch beside Check; on, the text is that of claudeCommand and mcpConfig; not for the other machine or without paths', () => {
  const button = (model) => nodesWhere(draw(model).body, (n) => n.getAttribute('data-act') === 'full');
  const off = modelOf(manyProjects(), '#/agents');
  const [b] = button(off);
  assert.equal(b.tagName, 'BUTTON');
  assert.equal(b.textContent, 'Full paths');
  assert.equal(b.getAttribute('role'), 'switch');
  assert.equal(b.getAttribute('aria-checked'), 'false');
  assert.equal(b.getAttribute('aria-pressed'), null);
  assert.equal(b.getAttribute('type'), 'button');
  assert.deepEqual(b.childNodes.map((n) => n.getAttribute('class')), ['track', null]);
  assert.equal(b.childNodes[0].childNodes[0].getAttribute('class'), 'knob');
  assert.ok(b.getAttribute('tabindex') === null || Number(b.getAttribute('tabindex')) >= 0);
  const acts = nodesWhere(draw(off).body, (n) => n.getAttribute('class') === 'acts')[0];
  const order = nodesWhere(acts, (n) => n.tagName === 'BUTTON').map((n) => n.getAttribute('data-act'));
  assert.deepEqual(order, ['full', 'check']);
  assert.equal(agentOf(off).text, 'claude mcp add -s user ksproxy -- ksproxy mcp --all-projects');
  const on = modelOf(manyProjects(), '#/agents', (ui) => { ui.full = true; });
  assert.equal(button(on)[0].getAttribute('aria-checked'), 'true');
  assert.equal(agentOf(on).text, claudeCommand(NODE_PATH, BIN_PATH, { project: null, everyProject: true }));
  assert.equal(copyOf(on, 'agent'), agentOf(on).text);
  const json = modelOf(manyProjects(), '#/agents', (ui) => { ui.full = true; ui.agent.program = 'json'; ui.agent.project = 'billing'; });
  assert.equal(agentOf(json).text, JSON.stringify(mcpConfig(NODE_PATH, BIN_PATH, 'billing', false), null, 2));
  const other = modelOf(manyProjects(), '#/agents', (ui) => { ui.full = true; ui.agent.machine = 'other'; });
  assert.equal(button(other).length, 0);
  assert.ok(!agentOf(other).text.includes(NODE_PATH));
  const none = modelOf(manyProjects(), '#/agents', (ui, data) => { ui.full = true; data.paths = null; });
  assert.equal(button(none).length, 0);
  assert.equal(agentOf(none).text, agentOf(off).text);
  const bad = modelOf(manyProjects(), '#/agents', (ui, data) => { ui.full = true; data.paths = { nodePath: null, binPath: BIN_PATH }; });
  assert.equal(agentOf(bad).text, agentOf(off).text);
});

test('Agents: each project of the choice has a state dot: filled when the project runs here, empty when it does not', () => {
  const doc = draw(modelOf(manyProjects(), '#/agents'));
  const [segment] = nodesWhere(doc.body, (n) => n.getAttribute('role') === 'group' && n.getAttribute('aria-label') === 'Projects');
  const buttons = segment.childNodes;
  assert.equal(buttons[0].textContent, 'All');
  assert.equal(byTag(buttons[0], 'span').length, 0);
  const dots = buttons.slice(1).map((b) => [b.textContent, byTag(b, 'span')[0].getAttribute('class')]);
  const own = (name) => manyProjects().find((l) => l.t === 'project' && l.project === name).own;
  assert.deepEqual(dots, buttons.slice(1).map((b) => [b.textContent, own(b.textContent) ? 'dot up' : 'dot off']));
  assert.ok(dots.some(([, c]) => c === 'dot up') && dots.some(([, c]) => c === 'dot off'));
});

// ------------------------------------------------------------------------------------------ icons, no Clear, whole lines

// The buttons of the dropdowns (data-combo) have a chevron and their own test; the others that hold an icon are icon buttons.
const iconButtons = (doc) => nodesWhere(doc.body, (n) => n.tagName === 'BUTTON' && n.getAttribute('data-combo') === null && byTag(n, 'svg').length > 0);

test('the search has a magnifier, the three filters stand in one box with a funnel and chevrons, on Overview, Logs and Secrets', () => {
  for (const [hash, fields] of [['#/overview', ['project', 'name', 'status']], ['#/logs', ['project', 'name', 'status']], ['#/secrets', ['secret-state', 'secret-project']]]) {
    const doc = draw(modelOf(manyProjects(), hash));
    const search = nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'search')[0];
    assert.equal(search.getAttribute('aria-label'), 'Search');
    assert.equal(search.getAttribute('placeholder'), null);
    assert.deepEqual(byTag(search.parentNode, 'svg').map((n) => n.getAttribute('class')), ['icon i-search']);
    const [group] = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'filters');
    assert.equal(group.getAttribute('aria-label'), 'Filter');
    const combos = byTag(group, 'button');
    assert.deepEqual(combos.map((n) => n.getAttribute('data-combo')), fields);
    assert.equal(byTag(group, 'svg').filter((n) => n.getAttribute('class') === 'icon i-filter').length, 1);
    assert.equal(byTag(group, 'svg').filter((n) => n.getAttribute('class') === 'icon i-chevron').length, fields.length);
    for (const combo of combos) assert.ok(combo.getAttribute('aria-label').length > 0);
    // No native select anywhere.
    assert.equal(byTag(doc.body, 'select').length, 0);
  }
  // The field of the list of targets has its magnifier too.
  const targets = draw(modelOf(manyProjects(), '#/targets'));
  assert.equal(byTag(nodesWhere(targets.body, (n) => n.getAttribute('data-act') === 'search')[0].parentNode, 'svg').length, 1);
});

test('no Clear button on any screen, and no word for it', () => {
  for (const hash of [...SCREENS, '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    const doc = draw(modelOf(manyProjects(), hash));
    assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'clear').length, 0, hash);
    assert.ok(!joined(doc).includes('Clear'), hash);
  }
});

test('every button that is an icon has a name and a tooltip, and its icon is hidden and follows the text colour', () => {
  let seen = 0;
  for (const hash of [...SCREENS, '#/targets/billing/pg/billing-db']) {
    const doc = draw(modelOf(manyProjects(), hash, (ui) => { ui.secret = 'billing\u0000BILLING_DB_PASSWORD'; ui.selected = 'billing 1:1:100'; }));
    for (const button of iconButtons(doc)) {
      seen += 1;
      // The name of a button is its aria-label and tooltip; Check and a switch are named by their words beside the icon.
      if (button.getAttribute('aria-label') === null) {
        assert.ok(button.textContent.length > 0, hash);
        continue;
      }
      assert.ok(button.getAttribute('aria-label').length > 0, hash);
      assert.equal(button.getAttribute('title'), button.getAttribute('aria-label'), hash);
      assert.ok(button.getAttribute('class').includes('iconbutton'), hash);
    }
    for (const svg of nodesWhere(doc.body, (n) => n.tagName === 'svg')) {
      assert.equal(svg.getAttribute('aria-hidden'), 'true');
      assert.equal(svg.getAttribute('stroke'), 'currentColor');
      assert.equal(svg.space, 'http://www.w3.org/2000/svg');
    }
  }
  assert.ok(seen > 8);
  // The copy buttons of Secrets and of Agents are icons too.
  const secrets = draw(modelOf(manyProjects(), '#/secrets', (ui) => { ui.secret = 'billing\u0000BILLING_DB_PASSWORD'; }));
  assert.deepEqual(nodesWhere(secrets.body, (n) => n.getAttribute('data-act') === 'copy').map((n) => n.getAttribute('data-what')), ['secret:set', 'secret:reconnect', 'secret:forget']);
  // The pager: previous and next are icons with a name.
  const foot = nodesWhere(draw(modelOf(manyProjects(), '#/logs')).body, (n) => n.getAttribute('class') === 'foot')[0];
  assert.deepEqual(nodesWhere(foot, (n) => n.tagName === 'BUTTON' && n.getAttribute('data-combo') === null).map((n) => [n.getAttribute('aria-label'), byTag(n, 'svg')[0].getAttribute('class')]),
    [['Previous page', 'icon i-left'], ['Next page', 'icon i-right']]);
});

test('the log table shows every cell whole: no title that repeats a cell, no truncation, one line a row', () => {
  const long = `get ${'a long argument '.repeat(40)}`;
  const doc = draw(modelOf([...oneProject(), logOf('billing', call({ command: long }), '1:1:900', 10)], '#/overview'));
  const rows = nodesWhere(doc.body, (n) => n.tagName === 'TR' && n.getAttribute('data-act') === 'row');
  assert.ok(rows.length > 4);
  for (const row of rows) {
    for (const cell of row.childNodes) assert.equal(cell.getAttribute('title'), null);
    assert.equal(row.childNodes.length, 6);
  }
  assert.equal(rows[0].childNodes[5].textContent, long);
  assert.ok(!joined(doc).includes('…'));
});

// One line of each kind that the table shows, so that each is clicked.
function everyKind() {
  const event = (name, extra, at, ago) => logOf('billing', { event: name, kind: 'pg', target: 'billing-db', ...extra }, at, ago);
  return [
    ...manyProjects(),
    event('session_start', { pid: 1 }, '1:3:1', 100),
    event('target_opening', { message: 'connecting' }, '1:3:2', 200),
    event('target_up', {}, '1:3:3', 300),
    event('target_warn', { message: 'slow' }, '1:3:4', 400),
    event('target_down', { message: 'gone' }, '1:3:5', 500),
    event('call_start', { command: 'sleep 5', tool: 'ssh_exec', kind: 'ssh', target: 'web1' }, '1:3:6', 600),
  ];
}

test('the popup is the same on Overview, Logs and the screen of a target; a line with no record shows its cells', () => {
  const lines = everyKind();
  const rowKeys = modelOf(lines).data.rows.map((row) => `${row.project} ${row.at}`);
  assert.ok(rowKeys.length >= 12);
  const statuses = new Set(modelOf(lines).data.rows.map((row) => row.status));
  for (const word of ['OPENING', 'UP', 'READY', 'DOWN', 'WARN', 'STARTED', 'ok', 'DENIED']) assert.ok(statuses.has(word), word);
  const dialogs = (doc) => nodesWhere(doc.body, (n) => n.tagName === 'DIALOG');
  for (const hash of ['#/overview', '#/logs', '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    for (const key of rowKeys) {
      const model = modelOf(lines, hash, (ui) => { ui.selected = key; });
      const row = model.data.rows.find((one) => `${one.project} ${one.at}` === key);
      const doc = draw(model);
      const [dialog] = dialogs(doc);
      assert.equal(dialogs(doc).length, 1, `${hash} ${key}`);
      const text = dialog.textContent;
      for (const cell of [row.status, row.time, row.kind, row.name]) assert.ok(text.includes(cell), `${hash} ${key} ${cell}`);
      assert.ok(text.includes(row.command), `${hash} ${key}`);
      // A line with no command (UP, OPENING, READY) has no box for it and no button that would copy nothing.
      assert.deepEqual(byTag(dialog, 'pre').map((n) => n.textContent), row.command === '' ? [] : [row.command]);
      assert.equal(nodesWhere(dialog, (n) => n.getAttribute('data-what') === 'command').length, row.command === '' ? 0 : 1);
      assert.equal(nodesWhere(dialog, (n) => n.getAttribute('data-what') === 'json').length, 1);
      assert.deepEqual(JSON.parse(copyOf(model, 'json')), { ...row, detail: {} });
      assert.equal(copyOf(model, 'command'), row.command);
    }
    assert.equal(dialogs(draw(modelOf(lines, hash)))[0].childNodes.length, 0, hash);
  }
  // A line that is gone from the table, and no line open: the dialog is empty.
  assert.equal(dialogs(draw(modelOf(lines, '#/overview', (ui) => { ui.selected = 'billing nothing'; })))[0].childNodes.length, 0);
  // No side panel any more, on any screen.
  for (const hash of SCREENS) assert.equal(nodesWhere(draw(modelOf(lines, hash, (ui) => { ui.selected = rowKeys[0]; })).body, (n) => (n.getAttribute('class') ?? '').includes('record')).length, 0, hash);
});

test('no screen has a narrow right column: the left column and the main area are the two areas, and the popup is at the end of the body', () => {
  for (const hash of ['#/overview', '#/targets', '#/logs', '#/secrets', '#/agents', '#/commands']) {
    const doc = draw(modelOf(manyProjects(), hash));
    const classes = nodesWhere(doc.body, () => true).map((n) => n.getAttribute('class') ?? '');
    assert.ok(!classes.includes('side') && !classes.includes('detail') && !classes.includes('cols targets'), hash);
    assert.equal(doc.body.childNodes[1].tagName, 'DIALOG');
  }
  // The areas of the grid, in the order of a narrow screen: list, main, side.
  for (const hash of ['#/overview', '#/targets']) {
    const grid = nodesWhere(draw(modelOf(manyProjects(), hash)).body, (n) => (n.getAttribute('class') ?? '').startsWith('cols'))[0];
    assert.deepEqual(grid.childNodes.map((n) => n.getAttribute('class').split(' ')[0]), ['a-list', 'a-main', 'a-side'], hash);
  }
});

test('a record that was read replaces the cells of the line, and the popup wraps the whole command', () => {
  const long = 'select '.repeat(900);
  const record = { ...recordOf('billing', '1:1:100', call({ command: long })), detail: { rule: 'a rule' } };
  const doc = draw(modelOf(oneProject(), '#/overview', (ui) => { ui.selected = 'billing 1:1:100'; ui.record = record; }));
  const [dialog] = nodesWhere(doc.body, (n) => n.tagName === 'DIALOG');
  assert.equal(byTag(dialog, 'pre')[0].textContent, record.command);
  assert.ok(dialog.textContent.includes('a rule'));
  assert.ok(record.command.length > 3000);
});

test('Since is local time: 15 Dec 14:03, the year only when it is not this year, the whole time as the tooltip', () => {
  const at = (y, m, d, h, min, sec = 0) => new Date(y, m, d, h, min, sec).toISOString();
  assert.deepEqual(sinceOf(at(2026, 11, 15, 14, 3, 7), NOW), { text: '15 Dec 14:03', full: '2026-12-15 14:03:07' });
  assert.deepEqual(sinceOf(at(2025, 0, 2, 9, 5), NOW), { text: '2 Jan 2025 09:05', full: '2025-01-02 09:05:00' });
  // Empty stays empty, nothing is nothing, and a text that is no time stays as it is.
  assert.deepEqual(sinceOf('', NOW), { text: '', full: null });
  assert.deepEqual(sinceOf(null, NOW), { text: '', full: null });
  assert.deepEqual(sinceOf('not a time', NOW), { text: 'not a time', full: null });
  const doc = draw(modelOf(manyProjects(), '#/secrets', (ui, data) => { data.secrets.get('billing').items[0].since = at(2026, 11, 15, 14, 3, 7); }));
  const cells = nodesWhere(doc.body, (n) => n.tagName === 'TD' && n.textContent === '15 Dec 14:03');
  assert.equal(cells.length, 1);
  assert.equal(cells[0].getAttribute('title'), '2026-12-15 14:03:07');
  // A short table is as high as its rows: the box is the one that fits.
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'logbox fit').length, 1);
});

test('the colour, the rules and the secrets of a target have their icons', () => {
  const doc = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'));
  const classes = nodesWhere(doc.body, (n) => n.tagName === 'svg').map((n) => n.getAttribute('class'));
  for (const name of ['check', 'cross', 'key']) assert.ok(classes.includes(`icon i-${name}`), name);
  const secrets = draw(modelOf(manyProjects(), '#/secrets'));
  const dots = nodesWhere(secrets.body, (n) => n.tagName === 'TD').flatMap((td) => byTag(td, 'span')).map((n) => n.getAttribute('class')).filter((c) => c !== null && c.startsWith('dot'));
  assert.ok(dots.includes('dot up'));
  assert.ok(dots.includes('dot down'));
  assert.ok(dots.includes('dot off'));
});

test('the Name column has a width in characters from the longest name shown, the Time column from the longest time shown, and the other columns have none', () => {
  const doc = draw(modelOf(manyProjects(), '#/overview'));
  const widthOf = (d) => nodesWhere(d.body, (n) => n.tagName === 'COL').map((n) => [n.getAttribute('class'), n.styleValues.width ?? null]);
  const longest = Math.max(...modelOf(manyProjects()).data.rows.map((row) => row.name.length));
  assert.deepEqual(widthOf(doc), [['time', 'calc(8ch + 20px)'], ['kind', null], ['name', `calc(${longest}ch + 16px)`], ['status', null], ['duration', null], ['command', null]]);
  // The screen of a target has no Name column, so no width.
  const target = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'));
  assert.deepEqual(widthOf(target).map(([name]) => name), ['time', 'status', 'duration', 'command']);
  assert.deepEqual(widthOf(target).map(([, width]) => width), ['calc(8ch + 20px)', null, null, null]);
  // The width comes from the store, not from the rows shown: a filter does not change it.
  const filtered = draw(modelOf(manyProjects(), '#/overview', (ui) => { ui.search.logs = 'ttl'; }));
  assert.deepEqual(widthOf(filtered), widthOf(doc));
});

test('the lanes of Overview: grouped by project, the target name alone, a target with no call is one thin row', () => {
  const doc = draw(modelOf(manyProjects()));
  const lanes = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel lanes')[0];
  assert.equal(lanes.childNodes[0].textContent, 'Last 10 minutes' + 'allowed' + 'denied');
  const groups = lanes.childNodes.slice(1);
  assert.deepEqual(groups.map((g) => g.getAttribute('class')), ['lg', 'lg']);
  assert.deepEqual(groups.map((g) => g.childNodes[0].textContent), ['billing', 'default']);
  assert.ok(groups.every((g) => g.childNodes[0].getAttribute('class') === 'lgh' && g.childNodes[0].getAttribute('title') === g.childNodes[0].textContent));
  const laneOf = (name) => nodesWhere(lanes, (n) => (n.getAttribute('class') ?? '').startsWith('lane') && n.textContent.includes(name))[0];
  const web1 = laneOf('web1');
  // The label is the target alone; its title and its link say the project.
  const link = nodesWhere(web1, (n) => n.tagName === 'A')[0];
  assert.equal(link.textContent, 'web1');
  assert.equal(link.getAttribute('title'), 'default/web1');
  assert.equal(link.getAttribute('href'), '#/targets/default/ssh/web1');
  // A lane with calls has its chart; one without has a flat line, and no chart.
  const busy = laneOf('billing-db');
  assert.equal(busy.getAttribute('class'), 'lane');
  assert.equal(nodesWhere(busy, (n) => n.getAttribute('data-scale') !== null).length, 1);
  const idle = nodesWhere(lanes, (n) => n.getAttribute('class') === 'lane idle');
  assert.ok(idle.length > 0);
  for (const lane of idle) {
    assert.equal(nodesWhere(lane, (n) => n.getAttribute('data-scale') !== null).length, 0);
    assert.equal(nodesWhere(lane, (n) => n.getAttribute('class') === 'flat').length, 1);
    assert.deepEqual(lane.childNodes.slice(-2).map((n) => n.textContent), ['', '0']);
  }
  // A project with no target has no group.
  const none = draw(modelOf(noProject()));
  assert.equal(nodesWhere(none.body, (n) => n.getAttribute('class') === 'lg').length, 0);
});

test('Targets: the list has a heading with the count of targets, and a row with a dot, the name, the kind and no count of calls', () => {
  const doc = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'));
  const list = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'a-list list')[0];
  const heads = nodesWhere(list, (n) => n.tagName === 'H3');
  assert.deepEqual(heads.map((h) => h.textContent), ['billing3 targets', 'default3 targets', 'Forwards']);
  const [first] = heads;
  assert.deepEqual(first.childNodes.map((n) => n.getAttribute('class')), ['gname', 'gn']);
  assert.equal(first.childNodes[0].getAttribute('title'), 'billing');
  // The heading of the forwards is the word, with no count and no title.
  assert.deepEqual(heads[2].childNodes.map((n) => [n.getAttribute('class'), n.getAttribute('title')]), [['gname', null]]);
  const items = nodesWhere(list, (n) => (n.getAttribute('class') ?? '').startsWith('item'));
  assert.equal(items.length, 7);
  for (const item of items) {
    assert.deepEqual(item.childNodes.map((n) => (n.getAttribute('class') ?? '').split(' ')[0]), ['dot', 'name', 'kindtag']);
    assert.equal(item.childNodes[1].getAttribute('title'), item.childNodes[1].textContent);
  }
  const chosen = items.find((n) => n.getAttribute('class') === 'item on');
  assert.equal(chosen.childNodes[1].textContent, 'billing-db');
  assert.equal(chosen.textContent, 'billing-dbpg');
  // The group count follows the search.
  const found = draw(modelOf(manyProjects(), '#/targets', (ui) => { ui.search.targets = 'k8s'; }));
  assert.deepEqual(nodesWhere(found.body, (n) => n.tagName === 'H3').map((h) => h.textContent), ['default1 target']);
});

test('Rules: no rule and ksproxy check are links to the denied calls, only with calls, with a full explanation as the title', () => {
  const doc = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'));
  const rules = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel rules')[0];
  const links = nodesWhere(rules, (n) => n.getAttribute('data-act') === 'rule-denied');
  assert.deepEqual(links.map((n) => n.getAttribute('class')), ['rule link', 'rule link']);
  assert.deepEqual(links.map((n) => n.tagName), ['A', 'A']);
  assert.deepEqual(links.map((n) => n.childNodes[0].textContent), ['no rule', 'ksproxy check']);
  assert.deepEqual(links.map((n) => n.childNodes[2].textContent), ['4', '1']);
  assert.deepEqual(links.map((n) => n.getAttribute('title')), [
    'Denied because no rule of the file allows the call, or the list is empty.',
    'Denied by a check of ksproxy itself: a shell trick, a closed flag, a write on a read-only target, or a word that no rule names.',
  ]);
  assert.deepEqual(links.map((n) => [n.getAttribute('href'), n.getAttribute('data-project'), n.getAttribute('data-name')]), [
    ['#/logs', 'billing', 'billing/billing-db'], ['#/logs', 'billing', 'billing/billing-db'],
  ]);
  // The other rows are plain, and both refusals are marked as refusals.
  const plain = nodesWhere(rules, (n) => n.getAttribute('class') === 'rule');
  assert.ok(plain.length >= 4 && plain.every((n) => n.tagName === 'DIV' && n.getAttribute('data-act') === null));
  assert.deepEqual(links.map((n) => n.childNodes[0].getAttribute('class')), ['kind no-rule', 'kind built-in']);
  // A target with no refusal of these kinds has no such row.
  const quiet = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db', (ui, data) => {
    const key = [...data.counts.keys()].find((k) => k.includes('billing-db'));
    data.counts.set(key, { ...data.counts.get(key), rules: data.counts.get(key).rules.filter((r) => r.rule !== 'no-rule' && r.rule !== 'built-in') });
  }));
  assert.equal(nodesWhere(quiet.body, (n) => n.getAttribute('data-act') === 'rule-denied').length, 0);
});

test('the Time cell shows the day before the time for a line that is not from today, as Since does; today stays hh:mm:ss', () => {
  const DAY = 24 * 60 * 60 * 1000;
  const at = (n, ago) => ({ ...logOf('shop', call({ command: `c${n}` }), `1:1:${n}`, ago), time: `10:0${n}:07` });
  const lines = [at(1, 0), at(2, 3 * DAY), at(3, 400 * DAY), { ...at(4, 0), ms: null }, { ...at(5, 0), ms: 'x' }];
  const cells = (change = () => {}) => tableRows(draw(modelOf([{ t: 'projects', names: ['shop'], problem: false }, ...lines], '#/logs', change))).map((row) => row[0]);
  // NOW is 15 Dec 2026, 14:02:30: 3 days ago is 12 Dec, 400 days ago is in 2025 (the year shows); a line with no finite ms has its time alone, and comes last (the later one first).
  assert.deepEqual(cells(), ['10:01:07', '12 Dec 10:02:07', '10 Nov 2025 10:03:07', '10:05:07', '10:04:07']);
  // Just before and just after midnight of now: 23:59 of yesterday has a day, 00:00 of today has none.
  const midnight = new Date(2026, 11, 15, 0, 0, 0).getTime();
  const edge = [{ ...at(1, 0), ms: midnight - 1000 }, { ...at(2, 0), ms: midnight }];
  assert.deepEqual(tableRows(draw(modelOf([{ t: 'projects', names: ['shop'], problem: false }, ...edge], '#/logs'))).map((row) => row[0]), ['10:02:07', '14 Dec 10:01:07']);
  // The Time column is as wide as the longest time shown.
  const widths = (rows) => nodesWhere(draw(modelOf([{ t: 'projects', names: ['shop'], problem: false }, ...rows], '#/logs')).body, (n) => n.tagName === 'COL')[0].styleValues.width;
  assert.equal(widths([at(1, 0)]), 'calc(8ch + 20px)');
  assert.equal(widths([at(1, 0), at(2, 3 * DAY)]), 'calc(15ch + 20px)');
  assert.equal(widths([at(3, 400 * DAY)]), 'calc(20ch + 20px)');
  // The popup head says the same: the row opened gives the ms, also when the whole record has come (it has no ms).
  const head = (change) => nodesWhere(draw(modelOf([{ t: 'projects', names: ['shop'], problem: false }, ...lines], '#/logs', change)).body, (n) => n.getAttribute('class') === 'popup-head')[0].childNodes[2].textContent;
  assert.equal(head((ui) => { ui.selected = 'shop 1:1:2'; }), '12 Dec 10:02:07');
  assert.equal(head((ui) => { ui.selected = 'shop 1:1:1'; }), '10:01:07');
  assert.equal(head((ui) => { ui.selected = 'shop 1:1:2'; ui.record = recordOf('shop', '1:1:2', call()); ui.record.time = '10:02:07'; }), '12 Dec 10:02:07');
  assert.equal(head((ui, data) => { ui.selected = 'shop 1:1:2'; ui.record = { ...recordOf('shop', '1:1:2', call()), time: '10:02:07' }; data.rows = []; }), '10:02:07');
});

test('a filter that no loaded line has stays chosen: the box shows the choice, not its own name', () => {
  const model = modelOf(oneProject(), '#/logs', (ui) => { ui.filters.name = 'shop/web1'; ui.filters.status = 'DENIED'; });
  const choices = (field) => filterChoices(model, field);
  assert.equal(choices('name').value, 'shop/web1');
  assert.ok(choices('name').values.includes('shop/web1'));
  assert.ok(choices('status').values.includes('DENIED'));
  // Nothing chosen adds nothing; a value that is held is not doubled.
  const plain = modelOf(oneProject(), '#/logs');
  assert.deepEqual(filterChoices(plain, 'name').values, [...new Set(filterChoices(plain, 'name').values)]);
});
