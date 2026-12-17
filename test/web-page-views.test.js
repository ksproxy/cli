import test from 'node:test';
import assert from 'node:assert/strict';
import { agentOf, copyOf, hashOf, olderOf, routeOf, secretCommands, secretRows, shownSecrets } from '../src/web/page/views.js';
import { shownRows } from '../src/web/page/log-table.js';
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

const SCREENS = ['#/overview', '#/targets', '#/logs', '#/secrets', '#/agents'];
const KNOWN_TAGS = new Set(['BODY', 'DIV', 'HEADER', 'SPAN', 'NAV', 'A', 'MAIN', 'H1', 'H2', 'H3', 'P', 'SECTION', 'TABLE', 'THEAD', 'TBODY', 'TR', 'TH', 'TD', 'INPUT', 'SELECT', 'OPTION', 'BUTTON', 'PRE', 'COLGROUP', 'COL', 'svg', 'path', 'circle', 'rect', 'line', 'polyline', 'g']);
const joined = (doc) => texts(doc.body).join('\n');

test('each screen draws with no project, with one and with many, and the menu stands on each', () => {
  for (const [label, lines] of [['none', noProject()], ['one', oneProject()], ['many', manyProjects()], ['nothing at all', []]]) {
    for (const hash of SCREENS) {
      const doc = draw(modelOf(lines, hash));
      const text = joined(doc);
      for (const word of ['ksproxy', 'Overview', 'Targets', 'Logs', 'Secrets', 'Agents']) assert.ok(text.includes(word), `${label} ${hash} ${word}`);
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
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('class') === 'lane').length, 6);
  assert.ok(text.includes('127.0.0.1:3000'));
  assert.ok(text.includes('Open to every program on this machine'));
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
  // The calls and the denied calls of the last 24 hours add up over every target.
  assert.ok(text.includes('124 calls'));
  assert.ok(text.includes('12 denied'));
});

test('the lanes of Overview share one scale that grows only in steps', () => {
  const scales = (lines) => nodesWhere(draw(modelOf(lines)).body, (n) => n.getAttribute('data-scale') !== null).map((n) => n.getAttribute('data-scale'));
  const one = (n) => [...oneProject(), { ...manyProjects().find((l) => l.t === 'counts'), minutes: [{ at: Math.floor(NOW / 60000) * 60000, allowed: n, denied: 0 }] }];
  assert.deepEqual([...new Set(scales(oneProject()))], ['5']);
  assert.deepEqual([...new Set(scales(one(6)))], ['10']);
  assert.deepEqual([...new Set(scales(one(21)))], ['50']);
  assert.deepEqual([...new Set(scales(one(51)))], ['100']);
});

test('Targets: the list by project with the port forwards, one target with its rules, hours, settings, secrets and logs', () => {
  const doc = draw(modelOf(manyProjects(), '#/targets'));
  const text = joined(doc);
  for (const word of ['billing', 'default', 'billing-db', 'k8s-dev', 'grafana-ui', 'Port forwards', 'Rules', 'Settings', 'Calls per hour', 'BILLING_DB_PASSWORD', 'readOnly', 'the billing-db target', 'select count(*) from invoices']) {
    assert.ok(text.includes(word), word);
  }
  assert.ok(text.includes('4 up'));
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
  assert.ok(!joined(draw(model('.*'))).includes('Port forwards'));
  // A target line that has not come yet still has its place in the list.
  const early = modelOf(manyProjects(), '#/targets', (ui, data) => { data.targets.delete('default\u0000ssh\u0000web1'); });
  assert.equal(nodesWhere(draw(early).body, (n) => (n.getAttribute('class') ?? '').startsWith('item')).length, 7);
  assert.deepEqual(list('web1').length, 1);
});

test('Logs: the table, the filters, the chart of minutes, and the button Older', () => {
  const doc = draw(modelOf(manyProjects(), '#/logs'));
  const text = joined(doc);
  assert.ok(text.includes('Calls per minute'));
  assert.ok(text.includes('Older'));
  const older = nodesWhere(doc.body, (n) => n.getAttribute('data-act') === 'older')[0];
  assert.equal(older.getAttribute('disabled'), null);
  const none = nodesWhere(draw(modelOf(noProject(), '#/logs')).body, (n) => n.getAttribute('data-act') === 'older')[0];
  assert.equal(none.getAttribute('disabled'), '');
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
    // The record is open on every screen that has a log table, and its command is there whole; Secrets and Agents have none.
    if (hash === '#/agents') assert.ok(!joined(doc).includes(long), hash);
    else if (hash !== '#/secrets') assert.ok(joined(doc).includes(long), hash);
  }
  const doc = draw(modelOf(lines, '#/logs', (ui) => { ui.record = recordOf('billing', '1:1:950', entry); }));
  const cell = nodesWhere(doc.body, (n) => n.tagName === 'TD' && n.textContent === long)[0];
  assert.ok(cell.textContent.includes('<img src=x onerror=alert(1)>‮'));
  assert.equal(cell.childNodes.length, 0);
  const rows = tableRows(doc);
  assert.ok(rows.every((cells) => cells.length === 6));
});

test('one record: its command, rule, reason, from, reviewer and size, and the copy buttons', () => {
  const entry = call({
    rule: 'review', review: { certainty: 'sure', reason: 'shows usage numbers only' }, from: 'this machine', stdoutBytes: 380, stderrBytes: 8,
  });
  const record = recordOf('billing', '1:1:100', entry);
  const model = modelOf(oneProject(), '#/logs', (ui) => { ui.record = record; ui.selected = 'billing 1:1:100'; });
  const text = joined(draw(model));
  for (const word of ['Rule', 'review', 'From', 'this machine', 'Reviewer', 'sure: shows usage numbers only', 'Size', '388 B', 'JSON', 'uptime']) assert.ok(text.includes(word), word);
  assert.ok(!text.includes('Reason'));
  // The copy buttons are icons with a name and a tooltip; the second shows JSON beside its icon.
  const buttons = nodesWhere(draw(model).body, (n) => n.getAttribute('data-act') === 'copy' && n.getAttribute('class').includes('iconbutton'));
  assert.deepEqual(buttons.map((b) => [b.getAttribute('data-what'), b.getAttribute('aria-label'), b.getAttribute('title'), b.textContent]),
    [['command', 'Copy', 'Copy', ''], ['json', 'Copy JSON', 'Copy JSON', 'JSON']]);
  assert.ok(buttons.every((b) => byTag(b, 'svg').length === 1));
  const refused = recordOf('billing', '1:1:100', call({ decision: 'refused', short: 'not on allowlist', reason: 'a long reason' }));
  const plain = joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = refused; ui.selected = 'billing 1:1:100'; })));
  assert.ok(plain.includes('Reason'));
  assert.ok(!plain.includes('Size'));
  const bare = { ...recordOf('billing', '1:1:100', call()), detail: {} };
  const none = joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = bare; ui.selected = 'billing 1:1:100'; })));
  assert.ok(!none.includes('Rule'));
  const half = { ...bare, detail: { stderrBytes: 5 } };
  assert.ok(joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = half; ui.selected = 'billing 1:1:100'; }))).includes('5 B'));
  const half2 = { ...bare, detail: { stdoutBytes: 7 } };
  assert.ok(joined(draw(modelOf(oneProject(), '#/logs', (ui) => { ui.record = half2; ui.selected = 'billing 1:1:100'; }))).includes('7 B'));
  const selected = nodesWhere(draw(model).body, (n) => n.getAttribute('class') === 'sel');
  assert.equal(selected.length, 1);
  assert.equal(copyOf(model, 'command'), record.command);
  assert.deepEqual(JSON.parse(copyOf(model, 'json')), record);
  const copied = modelOf(oneProject(), '#/logs', (ui) => { ui.record = record; ui.selected = 'billing 1:1:100'; ui.copied = 'command'; });
  assert.ok(joined(draw(copied)).includes('✓'));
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
  assert.ok(text.includes('1 not used'));
  assert.ok(text.includes('not known here'));
  assert.ok(text.includes('billing/billing-db'));
  assert.ok(text.includes('variable') === false);
  assert.ok(text.includes('question'));
  const none = joined(draw(modelOf(manyProjects(), '#/secrets', (ui, data) => { data.remembered = null; data.secrets.delete('default'); })));
  assert.ok(!none.includes('1 not used'));
  assert.ok(!none.includes('not known here'));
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
  for (const word of ['Program', 'Machine', 'Projects', 'Claude Code', 'JSON', 'This', 'Other', 'All', 'Check', 'Network', 'Address', 'Last call', 'connected', 'not connected', 'wrong token', 'never', '192.0.2.31', 'claude-code 2.1']) assert.ok(text.includes(word), word);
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
  assert.ok(!joined(draw(closed)).includes('Open to every program'));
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

test('Overview says how many projects run; the lane shows the dot with its state as a title and no word', () => {
  const doc = draw(modelOf(manyProjects()));
  assert.ok(joined(doc).includes('2 of 3 projects running'));
  assert.ok(joined(draw(modelOf([]))).includes('0 of 0 projects running'));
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
  assert.ok(text((ui) => { ui.agent.project = 'billing'; }).includes('the folder where the command runs'));
  const json = text((ui) => { ui.agent.program = 'json'; });
  assert.ok(json.includes("your agent's own file") && !json.includes('Folder'));
  const seen = (change) => nodesWhere(draw(modelOf(manyProjects(), '#/agents', change)).body, (n) => n.getAttribute('class') === 'seen')[0].textContent;
  assert.equal(seen(() => {}), '');
  assert.equal(seen((ui) => { ui.check = 5; }), 'list_targets');
  const list = (project, ms, time) => ({ ...manyProjects().find((l) => l.t === 'log'), project, status: 'LIST', ms, time, at: `1:9:${ms}` });
  const lists = (data) => { for (const l of [list('billing', 10, '10:00:10'), list('default', 20, '10:00:20')]) data.lists.set(l.project, { ms: l.ms, time: l.time }); };
  assert.equal(seen((ui, data) => { ui.check = 5; lists(data); }), 'LIST 10:00:20');
  assert.equal(seen((ui, data) => { ui.check = 15; ui.agent.project = 'billing'; lists(data); }), 'list_targets');
  assert.equal(seen((ui, data) => { ui.check = 5; ui.agent.project = 'billing'; lists(data); }), 'LIST 10:00:10');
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

test('Agents: Full paths is a toggle button beside Check; on, the text is that of claudeCommand and mcpConfig; not for the other machine or without paths', () => {
  const button = (model) => nodesWhere(draw(model).body, (n) => n.getAttribute('data-act') === 'full');
  const off = modelOf(manyProjects(), '#/agents');
  const [b] = button(off);
  assert.equal(b.tagName, 'BUTTON');
  assert.equal(b.textContent, 'Full paths');
  assert.equal(b.getAttribute('aria-pressed'), 'false');
  assert.equal(b.getAttribute('type'), 'button');
  assert.ok(b.getAttribute('tabindex') === null || Number(b.getAttribute('tabindex')) >= 0);
  const acts = nodesWhere(draw(off).body, (n) => n.getAttribute('class') === 'acts')[0];
  const order = nodesWhere(acts, (n) => n.tagName === 'BUTTON').map((n) => n.getAttribute('data-act'));
  assert.deepEqual(order, ['check', 'full']);
  assert.equal(agentOf(off).text, 'claude mcp add -s user ksproxy -- ksproxy mcp --all-projects');
  const on = modelOf(manyProjects(), '#/agents', (ui) => { ui.full = true; });
  assert.equal(button(on)[0].getAttribute('aria-pressed'), 'true');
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
  assert.equal(nodesWhere(secrets.body, (n) => n.getAttribute('data-act') === 'older').length, 0);
  // Older keeps its text.
  const older = nodesWhere(draw(modelOf(manyProjects(), '#/logs')).body, (n) => n.getAttribute('data-act') === 'older')[0];
  assert.equal(older.textContent, 'Older');
  assert.equal(byTag(older, 'svg').length, 0);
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

test('the detail panel is on Overview, Logs and the screen of a target; a line with no record shows its cells', () => {
  const lines = everyKind();
  const rowKeys = modelOf(lines).data.rows.map((row) => `${row.project} ${row.at}`);
  assert.ok(rowKeys.length >= 12);
  const statuses = new Set(modelOf(lines).data.rows.map((row) => row.status));
  for (const word of ['OPENING', 'UP', 'READY', 'DOWN', 'WARN', 'STARTED', 'ok', 'DENIED']) assert.ok(statuses.has(word), word);
  for (const hash of ['#/overview', '#/logs', '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    const route = modelOf(lines, hash).ui.route;
    for (const key of rowKeys) {
      const model = modelOf(lines, hash, (ui) => { ui.selected = key; });
      const row = model.data.rows.find((one) => `${one.project} ${one.at}` === key);
      const doc = draw(model);
      const panels = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel record');
      // On the screen of a target only the lines of that target are in the table; the panel shows for a line that was opened.
      assert.equal(panels.length, 1, `${hash} ${key}`);
      const text = panels[0].textContent;
      for (const cell of [row.status, row.time, row.kind, row.name]) assert.ok(text.includes(cell), `${hash} ${key} ${cell}`);
      assert.ok(text.includes(row.command), `${hash} ${key}`);
      // A line with no command (UP, OPENING, READY) has no box for it and no button that would copy nothing.
      assert.deepEqual(byTag(panels[0], 'pre').map((n) => n.textContent), row.command === '' ? [] : [row.command]);
      assert.equal(nodesWhere(panels[0], (n) => n.getAttribute('data-what') === 'command').length, row.command === '' ? 0 : 1);
      assert.equal(nodesWhere(panels[0], (n) => n.getAttribute('data-what') === 'json').length, 1);
      assert.equal(panels[0].getAttribute('data-record'), '');
      assert.deepEqual(JSON.parse(copyOf(model, 'json')), { ...row, detail: {} });
      assert.equal(copyOf(model, 'command'), row.command);
    }
    assert.equal(nodesWhere(draw(modelOf(lines, hash)).body, (n) => n.getAttribute('class') === 'panel record').length, 0, hash);
    assert.ok(route);
  }
  // A line that is gone from the table, and no line open: no panel.
  assert.equal(nodesWhere(draw(modelOf(lines, '#/overview', (ui) => { ui.selected = 'billing nothing'; })).body, (n) => n.getAttribute('class') === 'panel record').length, 0);
});

test('where the panel stands: beside the log panel above Projects on Overview, above Settings on a target, beside the table on Logs', () => {
  const lines = manyProjects();
  const place = (hash) => {
    const doc = draw(modelOf(lines, hash, (ui) => { ui.selected = 'billing 1:1:100'; }));
    const [panel] = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel record');
    const siblings = panel.parentNode.childNodes.map((n) => n.getAttribute('class'));
    return [panel.parentNode.getAttribute('class'), siblings];
  };
  assert.deepEqual(place('#/overview'), ['side', ['panel record', 'panel projects', 'panel forwards', 'panel listener']]);
  const [side, kids] = place('#/targets/billing/pg/billing-db');
  assert.equal(side, 'side');
  assert.deepEqual(kids.slice(0, 2), ['panel record', 'panel settings']);
  assert.deepEqual(place('#/targets/billing/fwd/grafana-ui'), ['side', ['panel record']]);
  assert.deepEqual(place('#/logs'), ['cols', ['panel logs', 'panel record']]);
});

test('a record that was read replaces the cells of the line, and the panel wraps the whole command', () => {
  const long = 'select '.repeat(900);
  const record = { ...recordOf('billing', '1:1:100', call({ command: long })), detail: { rule: 'a rule' } };
  const doc = draw(modelOf(oneProject(), '#/overview', (ui) => { ui.selected = 'billing 1:1:100'; ui.record = record; }));
  const [panel] = nodesWhere(doc.body, (n) => n.getAttribute('class') === 'panel record');
  assert.equal(byTag(panel, 'pre')[0].textContent, record.command);
  assert.ok(panel.textContent.includes('a rule'));
  assert.ok(record.command.length > 3000);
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

test('the Name column has a width in characters from the longest name shown, and the other columns have none', () => {
  const doc = draw(modelOf(manyProjects(), '#/overview'));
  const widthOf = (d) => nodesWhere(d.body, (n) => n.tagName === 'COL').map((n) => [n.getAttribute('class'), n.styleValues.width ?? null]);
  const longest = Math.max(...modelOf(manyProjects()).data.rows.map((row) => row.name.length));
  assert.deepEqual(widthOf(doc), [['time', null], ['kind', null], ['name', `calc(${longest}ch + 16px)`], ['status', null], ['duration', null], ['command', null]]);
  // The screen of a target has no Name column, so no width.
  const target = draw(modelOf(manyProjects(), '#/targets/billing/pg/billing-db'));
  assert.deepEqual(widthOf(target).map(([name]) => name), ['time', 'status', 'duration', 'command']);
  assert.ok(widthOf(target).every(([, width]) => width === null));
  // The width comes from the store, not from the rows shown: a filter does not change it.
  const filtered = draw(modelOf(manyProjects(), '#/overview', (ui) => { ui.search.logs = 'ttl'; }));
  assert.deepEqual(widthOf(filtered), widthOf(doc));
});
