// The five screens, as pure functions: the model gives a tree of plain arrays (see dom.js), and nothing here touches a
// node, a timer or the network. The model is { data, ui, now }: data is the store of store.js, ui is what the person
// chose (see the top of run.js), now is the time in ms. All text of its own comes from words.js; everything else is data,
// and is only ever a text. No screen holds the connection of a target: the data has none, and its description stands.

import { agentText } from './agent-text.js';
import {
  HOUR_MS, bars, hourSeries, minuteSeries, peak, scaleOf,
} from './charts.js';
import { icon } from './icons.js';
import {
  ALL_COLUMNS, TARGET_COLUMNS, filterBox, filterGroup, logBar, logTable, pauseButton, searchBox, shownRows,
} from './log-table.js';
import { forwardKey, rowKey, targetKey } from './store.js';
import { WORDS } from './words.js';

export const SCREENS = ['overview', 'targets', 'logs', 'secrets', 'agents'];

const pad = (n) => String(n).padStart(2, '0');
const NO_COUNTS = { hours: [], minutes: [], rules: [] };
const EMPTY_PROJECT = { targets: [], forwards: [], word: null, error: null };
// The filters and the search of the log table do not apply to the table of one target.
const NO_FILTERS = { search: { logs: '' }, filters: { project: '', name: '', status: '' } };

// A decoded part of an address, or the part itself when it is not well formed.
function decode(part) {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

// The route of an address of the page, `#/targets/billing/pg/billing-db`: the screen, and for Targets one target.
export function routeOf(hash) {
  const parts = hash.replace(/^#\/?/, '').split('/').map(decode);
  const screen = SCREENS.includes(parts[0]) ? parts[0] : 'overview';
  const [, project = null, kind = null, name = null] = parts;
  return screen === 'targets' && name !== null ? { screen, project, kind, name } : { screen, project: null, kind: null, name: null };
}

// The address of a route.
export function hashOf(route) {
  const base = `#/${route.screen}`;
  return route.name === null ? base : `${base}/${[route.project, route.kind, route.name].map(encodeURIComponent).join('/')}`;
}

const linkOf = (project, kind, name) => hashOf({
  screen: 'targets', project, kind, name,
});

// A time as the files have it, as hours and minutes of this machine; a text that is no time stays as it is.
export function clock(text) {
  const ms = Date.parse(text);
  if (Number.isNaN(ms)) return text;
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const descriptionOf = (target) => (target === undefined || target.description === null ? '' : target.description);
const countsOf = (data, project, kind, name) => data.counts.get(targetKey(project, kind, name)) ?? NO_COUNTS;
const lineOf = (data, project) => data.projects.get(project) ?? EMPTY_PROJECT;
const sum = (list, name) => list.reduce((total, one) => total + one[name], 0);

// The calls of the last 24 hours of every target, and how many were denied.
function totals(data) {
  const hours = [...data.counts.values()].flatMap((counts) => counts.hours);
  const denied = sum(hours, 'denied');
  return { calls: sum(hours, 'allowed') + denied, denied };
}

const dot = (state) => ['span', { class: `dot ${state}` }];
const laneDot = (state) => ['span', { class: `dot ${state}`, title: state }];
const stateTree = (state) => ['span', { class: 'state' }, dot(state), state];
const stat = (text, kind = '') => ['span', { class: `stat ${kind}` }, text];

function title(screen, ...stats) {
  return ['div', { class: 'title' }, ['h1', {}, WORDS.menu[screen]], ...stats];
}

const callStats = (data) => {
  const { calls, denied } = totals(data);
  return [stat(`${calls} ${WORDS.calls}`), stat(`${denied} ${WORDS.denied}`, 'denied')];
};

const panel = (name, ...children) => ['section', { class: `panel ${name}` }, ...children];
const heading = (text, ...more) => ['div', { class: 'head' }, ['h2', {}, text], ...more];
const legend = () => ['span', { class: 'legend' }, ['span', { class: 'ok' }, WORDS.allowed], ['span', { class: 'den' }, WORDS.denied]];

// The chart of the hours of a list of counts lines, and of its minutes.
// Only every 6th hour has its label: 24 of them do not fit in a narrow chart.
const hourLabel = (slot) => (new Date(slot.at).getHours() % 6 === 0 ? pad(new Date(slot.at).getHours()) : '');
const minuteLabel = (slot) => (new Date(slot.at).getMinutes() % 15 === 0 ? `${pad(new Date(slot.at).getHours())}:${pad(new Date(slot.at).getMinutes())}` : '');

// A button with the copy icon (a tick for a moment after the copy), and, when it has one, a short text beside it. The name
// and the tooltip are the label, so the button has a name for a screen reader also when it shows only the icon.
function copyButton(ui, what, label = WORDS.copy, shown = null) {
  return ['button', {
    type: 'button', class: shown === null ? 'copy iconbutton' : 'copy iconbutton wide', 'data-act': 'copy', 'data-what': what, 'aria-label': label, title: label,
  }, ui.copied === what ? ['span', { class: 'tick' }, WORDS.copied] : icon('copy'), shown];
}

// ---------------------------------------------------------------------------------------------------------------- Overview

// What needs the person: targets that are down or skipped, a secret that is missing, a project that cannot be read and a
// token that is not good or ends within three days.
function needs(model) {
  const { data, now } = model;
  const items = [];
  for (const project of data.names) {
    const line = lineOf(data, project);
    if (line.error !== null) items.push([`${project} ${line.error}`, '#/overview']);
    for (const { kind, name } of line.targets) {
      const target = data.targets.get(targetKey(project, kind, name));
      if (target !== undefined && (target.state === 'down' || target.state === 'skipped')) {
        items.push([`${project}/${name} ${target.state} ${clock(target.since)}`, linkOf(project, kind, name)]);
      }
    }
    const secrets = data.secrets.get(project);
    for (const item of secrets === undefined ? [] : secrets.items) {
      if (item.state === 'missing') items.push([`${item.name} ${WORDS.secret.missing}`, '#/secrets']);
    }
  }
  const { listener } = data;
  if (listener.on && listener.token.state !== 'ok') items.push([`${WORDS.token} ${listener.token.state}`, '#/agents']);
  else if (listener.on && Date.parse(listener.token.expires) - now < 3 * 24 * HOUR_MS) items.push([`${WORDS.token} ${listener.token.expires.slice(0, 10)}`, '#/agents']);
  return items;
}

// A lane for each target: its calls of the last ten minutes, on a scale that all lanes share.
function lanes(model) {
  const { data, now } = model;
  const found = data.names.flatMap((project) => lineOf(data, project).targets.map(({ kind, name }) => {
    const slots = minuteSeries([countsOf(data, project, kind, name).minutes], now, 10);
    return { project, kind, name, slots };
  }));
  const scale = scaleOf(Math.max(0, ...found.map((one) => peak(one.slots))));
  return panel('lanes', heading(WORDS.charts.ten, legend()),
    ...found.map(({
      project, kind, name, slots,
    }) => ['div', { class: 'lane', key: targetKey(project, kind, name) },
      laneDot((data.targets.get(targetKey(project, kind, name)) ?? { state: null }).state),
      ['a', { href: linkOf(project, kind, name), class: 'name' }, `${project}/${name}`],
      bars(slots, scale, () => '', 'chart small'),
      ['span', { class: 'n den' }, sum(slots, 'denied') === 0 ? '' : String(sum(slots, 'denied'))],
      ['span', { class: 'n' }, String(sum(slots, 'allowed') + sum(slots, 'denied'))]]));
}

const projectRow = (data, project) => {
  const line = lineOf(data, project);
  return ['div', { class: 'row', key: project },
    ['span', { class: 'name' }, project],
    ['span', { class: 'word' }, line.word],
    ['span', { class: 'dots' }, ...line.targets.map(({ kind, name }) => dot((data.targets.get(targetKey(project, kind, name)) ?? { state: null }).state))],
    ['span', { class: 'n' }, String(line.targets.length)]];
};

// The port forwards of every project: name, where it listens on this machine, state, and its warning.
function forwardRows(data) {
  return data.names.flatMap((project) => lineOf(data, project).forwards.map((name) => ({ project, name, line: data.forwards.get(forwardKey(project, name)) })))
    .filter(({ line }) => line !== undefined)
    .map(({ project, name, line }) => ['div', { class: 'row', key: forwardKey(project, name) },
      ['a', { href: linkOf(project, 'fwd', name), class: 'name' }, name],
      ['span', { class: 'mono' }, `127.0.0.1:${line.port}`],
      stateTree(line.state),
      line.open ? ['span', { class: 'warn' }, WORDS.warnings.open] : null]);
}

const clientRow = (client) => ['div', { class: 'row', key: `${client.from} ${client.client}` },
  ['span', { class: 'mono' }, client.from], ['span', {}, client.client], ['span', { class: 'n' }, String(client.calls)]];

// How many projects run: 2 of 3 projects running.
const runningText = (data) => {
  const running = data.names.filter((name) => String(lineOf(data, name).word).startsWith('running')).length;
  return `${running} ${WORDS.summary.of} ${data.names.length} ${WORDS.summary.projects} ${WORDS.summary.running}`;
};

export function overview(model) {
  const { data, ui } = model;
  const needed = needs(model);
  const rows = shownRows(data.rows, ui);
  const forwards = forwardRows(data);
  return [
    title('overview', stat(runningText(data)), ...callStats(data)),
    needed.length === 0 ? null : ['div', { class: 'needs' }, ...needed.map(([text, href], i) => ['a', { href, key: `${i} ${text}` }, text])],
    lanes(model),
    ['div', { class: 'cols' },
      panel('logs', heading(WORDS.menu.logs), logBar(model), logTable(rows, ALL_COLUMNS, ui.selected, data.nameWidth)),
      ['div', { class: 'side' },
        recordPanel(model),
        panel('projects', heading(WORDS.projects), ...data.names.map((project) => projectRow(data, project))),
        forwards.length === 0 ? null : panel('forwards', heading(WORDS.forwards), ...forwards),
        data.listener.on ? panel('listener', heading(WORDS.listener, ['span', { class: 'mono' }, data.listener.addresses.join(', ')]), ...data.listener.clients.map(clientRow)) : null]],
  ];
}

// ------------------------------------------------------------------------------------------------------------------ Targets

// The calls of a target in the last 24 hours.
const callsOf = (data, project, kind, name) => sum(countsOf(data, project, kind, name).hours, 'allowed') + sum(countsOf(data, project, kind, name).hours, 'denied');

// The list at the left: the targets of each project that pass the search, then the port forwards.
function targetList(model) {
  const { data, ui } = model;
  const query = ui.search.targets.toLowerCase();
  const groups = [];
  for (const project of data.names) {
    const line = lineOf(data, project);
    const items = line.targets.map(({ kind, name }) => ({
      project, kind, name, target: data.targets.get(targetKey(project, kind, name)),
    })).filter(({ target, kind, name }) => `${project}/${name} ${kind} ${descriptionOf(target)}`.toLowerCase().includes(query));
    const forwards = line.forwards.map((name) => ({ project, kind: 'fwd', name, target: data.forwards.get(forwardKey(project, name)) }))
      .filter(({ target, name }) => `${project}/${name} fwd ${descriptionOf(target)}`.toLowerCase().includes(query));
    groups.push({ project, items, forwards });
  }
  return groups;
}

function listItem(model, { project, kind, name, target }, chosen) {
  const state = target === undefined ? null : target.state;
  const on = chosen !== null && chosen.project === project && chosen.kind === kind && chosen.name === name;
  return ['a', {
    href: linkOf(project, kind, name), class: on ? 'item on' : 'item', key: targetKey(project, kind, name),
  }, dot(state), ['span', { class: 'name' }, name], ['span', { class: 'kind' }, kind], ['span', { class: 'n' }, String(callsOf(model.data, project, kind, name))]];
}

// The rules of a target with the calls each one allowed or denied, and the rules that no rule of the file explains.
function ruleRows(target, counts) {
  const byRule = new Map(counts.rules.map((one) => [one.rule, one]));
  const listed = target === undefined || target.rules === null ? [] : [
    ...target.rules.allow.map((text, i) => ({ id: `allow[${i}]`, label: WORDS.rule.allow, text })),
    ...target.rules.block.map((text, i) => ({ id: `block[${i}]`, label: WORDS.rule.block, text })),
  ];
  const extra = [['allow', WORDS.rule.allow], ['block', WORDS.rule.block], ['built-in', WORDS.rule.builtIn], ['reviewer', WORDS.rule.reviewer]]
    .filter(([id]) => byRule.has(id)).map(([id, label]) => ({ id, label, text: '' }));
  const all = [...listed, ...extra].map((one) => ({ ...one, ...(byRule.get(one.id) ?? { allowed: 0, denied: 0 }) }));
  const most = Math.max(1, ...all.map((one) => one.allowed + one.denied));
  return all.map((one) => ['div', { class: 'rule', key: one.id },
    ['span', { class: `kind ${one.label}` }, icon(one.id.startsWith('block') || one.id === 'built-in' ? 'cross' : 'check'), one.label],
    ['span', { class: 'text' }, one.text],
    ['span', { class: 'n' }, String(one.allowed + one.denied)],
    ['div', { class: 'meter' },
      ['div', { class: 'ok', style: { width: `${(one.allowed / most) * 100}%` } }],
      ['div', { class: 'den', style: { width: `${(one.denied / most) * 100}%` } }]]]);
}

const settingRows = (target) => (target === undefined ? [] : target.fields.map((field) => ['div', { class: 'row', key: field.name },
  ['span', {}, field.name], ['span', { class: 'mono' }, field.value]]));

// The names of the secrets that a target uses.
const secretNames = (data, project, kind, name) => secretRows(data)
  .filter((row) => row.uses.some((use) => use.project === project && use.kind === kind && use.name === name))
  .map((row) => ['div', { class: 'row', key: row.key }, icon('key'), ['a', { href: '#/secrets' }, row.name]]);

function targetDetail(model, chosen) {
  const { data } = model;
  const { project, kind, name } = chosen;
  const isForward = kind === 'fwd';
  const found = isForward ? data.forwards.get(forwardKey(project, name)) : data.targets.get(targetKey(project, kind, name));
  const counts = countsOf(data, project, kind, name);
  const slots = hourSeries([counts.hours], model.now);
  const rows = shownRows(data.rows, NO_FILTERS, chosen);
  const secretList = secretNames(data, project, kind, name);
  const head = heading(`${project}/${name}`, ['span', { class: 'kind' }, kind], stateTree(found === undefined ? null : found.state),
    ['span', { class: 'since' }, found === undefined || isForward ? '' : clock(found.since)]);
  return ['div', { class: 'detail' },
    panel('target', head,
      found === undefined || !found.description ? null : ['p', { class: 'desc' }, found.description],
      isForward && found !== undefined ? ['p', { class: 'mono' }, `127.0.0.1:${found.port}`] : null,
      isForward && found !== undefined && found.open ? ['p', { class: 'warn' }, WORDS.warnings.open] : null),
    isForward ? null : ['div', { class: 'cols' },
      panel('hours', heading(WORDS.charts.hour, legend()), bars(slots, scaleOf(peak(slots)), hourLabel)),
      panel('rules', heading(WORDS.rules), ...ruleRows(found, counts))],
    ['div', { class: 'cols' },
      panel('logs', heading(WORDS.menu.logs, pauseButton(data)), logTable(rows, TARGET_COLUMNS, model.ui.selected, data.nameWidth)),
      ['div', { class: 'side' },
        recordPanel(model),
        isForward ? null : panel('settings', heading(WORDS.settings), ...settingRows(found)),
        isForward || secretList.length === 0 ? null : panel('secrets', heading(WORDS.secretsOf), ...secretList)]]];
}

export function targets(model) {
  const { data, ui } = model;
  const groups = targetList(model);
  const all = groups.flatMap((group) => [...group.items, ...group.forwards]);
  const { route } = ui;
  const chosen = route.name === null ? (all[0] ?? null) : { project: route.project, kind: route.kind, name: route.name };
  const states = ['up', 'down'].map((state) => [state, [...data.targets.values()].filter((target) => target.state === state).length]);
  return [
    title('targets', ...states.map(([state, n]) => stat(`${n} ${WORDS.states[state]}`, state))),
    ['div', { class: 'cols targets' },
      ['div', { class: 'list' }, searchBox('targets', ui.search.targets),
        ...groups.filter((group) => group.items.length > 0).flatMap((group) => [['h3', { key: `h ${group.project}` }, group.project], ...group.items.map((item) => listItem(model, item, chosen))]),
        ...(groups.some((group) => group.forwards.length > 0) ? [['h3', { key: 'h forwards' }, WORDS.forwards]] : []),
        ...groups.flatMap((group) => group.forwards.map((item) => listItem(model, item, chosen)))],
      chosen === null ? ['div', { class: 'detail' }] : targetDetail(model, chosen)],
  ];
}

// ---------------------------------------------------------------------------------------------------------------------- Logs

// The place of the oldest row that Older reads before: of the project that is chosen, or of the oldest row. Null when no
// row is there, or when that project has no older lines.
export function olderOf(model) {
  const { data, ui } = model;
  const rows = data.rows.filter((row) => ui.filters.project === '' || row.project === ui.filters.project);
  const last = rows[rows.length - 1];
  return last === undefined || data.noOlder.has(last.project) ? null : { project: last.project, at: last.at };
}

const bytesOf = (detail) => {
  const out = detail.stdoutBytes;
  const err = detail.stderrBytes;
  return out === undefined && err === undefined ? null : `${(out ?? 0) + (err ?? 0)} B`;
};

// The rows of one record under its command: only those it has.
function detailRows(record) {
  const { detail } = record;
  const reviewer = detail.review === undefined ? null : `${detail.review.certainty}: ${detail.review.reason}`;
  return [
    [WORDS.detail.rule, detail.rule ?? null],
    [WORDS.detail.reason, detail.reason ?? detail.short ?? null],
    [WORDS.detail.from, detail.from ?? null],
    [WORDS.detail.reviewer, reviewer],
    [WORDS.detail.size, bytesOf(detail)],
  ].filter(([, value]) => value !== null).map(([label, value]) => ['div', { class: 'row', key: label }, ['span', {}, label], ['span', { class: 'mono' }, value]]);
}

// The record that the panel shows: the whole record when the page has read it, else, at once and when the server has none,
// the cells of the line that was opened, with no more fields. Null when no line is open (or the line is gone).
export function shownRecord(model) {
  const { ui, data } = model;
  if (ui.selected === null) return null;
  if (ui.record !== null) return ui.record;
  const row = data.rows.find((one) => rowKey(one) === ui.selected);
  return row === undefined ? null : { ...row, detail: {} };
}

// The detail of one line, on every screen with the log table: the whole command, wrapped, every field, and the copies.
function recordPanel(model) {
  const record = shownRecord(model);
  if (record === null) return null;
  // A line with no command (UP, OPENING, READY) has no empty box and no copy of nothing.
  return ['section', { class: 'panel record', 'data-record': '' },
    ['div', { class: 'head' }, ['span', { class: `status ${record.color}` }, record.status], ['span', { class: 'mono' }, record.duration], ['span', { class: 'since' }, record.time]],
    ['p', {}, ['span', { class: 'kind' }, record.kind], ['span', { class: 'name' }, record.name]],
    record.command === '' ? null : ['div', { class: 'cmd' }, ['pre', {}, record.command], copyButton(model.ui, 'command')],
    ...detailRows(record),
    copyButton(model.ui, 'json', WORDS.copyJson, WORDS.agents.json)];
}

// The chart of the calls of each minute: of the project and name chosen in the filters, or of all.
function minutePanel(model) {
  const { data, ui, now } = model;
  const lists = [...data.counts.values()]
    .filter((counts) => (ui.filters.project === '' || counts.project === ui.filters.project) && (ui.filters.name === '' || `${counts.project}/${counts.name}` === ui.filters.name))
    .map((counts) => counts.minutes);
  const slots = minuteSeries(lists, now, 60);
  return panel('minutes', heading(WORDS.charts.minute, legend()), bars(slots, scaleOf(peak(slots)), minuteLabel));
}

export function logs(model) {
  const { data, ui } = model;
  const rows = shownRows(data.rows, ui);
  return [
    title('logs', ...callStats(data)),
    ['div', { class: 'cols' },
      panel('logs', logBar(model), logTable(rows, ALL_COLUMNS, ui.selected, data.nameWidth),
        ['div', { class: 'foot' },
          ['button', {
            type: 'button', class: 'older', 'data-act': 'older', disabled: olderOf(model) === null,
          }, WORDS.older],
          ['span', { class: 'n', title: WORDS.charts.logs, 'aria-label': WORDS.charts.logs }, String(rows.length)]]),
      recordPanel(model)],
    minutePanel(model),
  ];
}

// -------------------------------------------------------------------------------------------------------------------- Secrets

const SOURCE_ORDER = ['env', 'command', 'store', 'typed'];

// One row for each secret of each project, and one for each remembered name that no project lists. A project that
// another terminal runs has no state or source, since only its own start knows them.
export function secretRows(data) {
  const rows = [];
  for (const project of data.names) {
    const line = data.secrets.get(project);
    for (const item of line === undefined ? [] : line.items) {
      rows.push({
        key: `${project}\u0000${item.name}`,
        name: item.name,
        project,
        state: line.known ? item.state : null,
        source: line.known ? item.source : null,
        since: item.since,
        uses: item.usedBy.map((use) => ({ project, kind: use.kind, name: use.name })),
      });
    }
  }
  for (const item of data.remembered === null ? [] : data.remembered) {
    if (!rows.some((row) => row.name === item.name)) {
      rows.push({
        key: `\u0000${item.name}`, name: item.name, project: '', state: WORDS.secret.notUsed, source: 'store', since: item.since, uses: [],
      });
    }
  }
  return rows;
}

// The commands for a secret to copy: to set it, to connect its target again, and to forget it.
export function secretCommands(row) {
  const use = row.uses[0];
  const project = use === undefined || use.project === 'default' ? '' : `--project ${use.project} `;
  return {
    set: `ksproxy secrets set ${row.name}`,
    reconnect: use === undefined ? null : `ksproxy reconnect ${project}${use.name}`,
    forget: `ksproxy secrets forget ${row.name}`,
  };
}

const secretText = (row) => [row.name, row.project, row.source, WORDS.sources[row.source], ...row.uses.map((use) => `${use.project}/${use.name}`)].join(' ').toLowerCase();
// The dot of a state of a secret: set is up, missing is down, and the rest (not used, not known here) is an empty ring.
const STATE_DOTS = new Map([[WORDS.secret.set, 'up'], [WORDS.secret.missing, 'down']]);
const stateWord = (row) => (row.state === null ? WORDS.secret.unknown : row.state);

// Found by name, target, project and source: never by value, which the page does not have.
export function shownSecrets(rows, ui) {
  const query = ui.search.secrets.toLowerCase();
  const { state, project } = ui.secretFilters;
  return rows.filter((row) => (state === '' || row.state === state) && (project === '' || row.project === project)
    && (query === '' || secretText(row).includes(query)));
}

function secretPanel(model, rows) {
  const row = rows.find((one) => one.key === model.ui.secret);
  if (row === undefined) return null;
  const commands = secretCommands(row);
  const action = (name, label) => (commands[name] === null ? null : ['div', { class: 'action', key: name },
    ['span', {}, label], ['div', { class: 'cmd' }, ['pre', {}, commands[name]], copyButton(model.ui, `secret:${name}`)]]);
  return panel('secret',
    heading(row.name, ['span', { class: 'state' }, stateWord(row)],
      ['span', { class: 'chain' }, ...SOURCE_ORDER.map((source) => ['span', { class: source === row.source ? 'on' : null }, WORDS.sources[source]])]),
    action('set', WORDS.secretActions.set), action('reconnect', WORDS.secretActions.reconnect), action('forget', WORDS.secretActions.forget));
}

export function secrets(model) {
  const { data, ui } = model;
  const all = secretRows(data);
  const rows = shownSecrets(all, ui);
  const missing = all.filter((row) => row.state === WORDS.secret.missing).length;
  const unused = all.filter((row) => row.state === WORDS.secret.notUsed).length;
  const c = WORDS.secretColumns;
  return [
    title('secrets', stat(String(all.length)), missing === 0 ? null : stat(`${missing} ${WORDS.secret.missing}`, 'denied'), unused === 0 ? null : stat(`${unused} ${WORDS.secret.notUsed}`, 'warn')),
    panel('table',
      ['div', { class: 'bar' }, searchBox('secrets', ui.search.secrets),
        filterGroup(
          filterBox('secret-state', c.state, ui.secretFilters.state, [WORDS.secret.set, WORDS.secret.missing, WORDS.secret.notUsed]),
          filterBox('secret-project', WORDS.filters.project, ui.secretFilters.project, data.names),
        )],
      ['div', { class: 'logbox' }, ['table', { class: 'secrets' },
        ['thead', ['tr', ...[c.name, c.state, c.source, c.since, c.usedBy].map((label) => ['th', {}, label])]],
        ['tbody', ...rows.map((row) => ['tr', { key: row.key, class: row.key === ui.secret ? 'sel' : null, 'data-act': 'secret', 'data-key': row.key, tabindex: 0 },
          ['td', { class: 'mono' }, row.name], ['td', {}, ['span', { class: 'state' }, dot(STATE_DOTS.get(row.state) ?? 'off'), stateWord(row)]], ['td', {}, WORDS.sources[row.source] ?? ''],
          ['td', {}, row.since], ['td', {}, row.uses.map((use) => `${use.project}/${use.name}`).join(', ')]])]],
      rows.length === 0 ? ['div', { class: 'empty' }, WORDS.noSecrets] : null]),
    secretPanel(model, all),
  ];
}

// --------------------------------------------------------------------------------------------------------------------- Agents

// The choices of the Agents screen: the program, the machine, and the projects (all, or one).
function segment(group, label, options, current) {
  return ['div', { class: 'choice', key: group }, ['span', { class: 'lbl' }, label],
    ['div', { class: 'seg', role: 'group', 'aria-label': label },
      ...options.map(([value, text]) => ['button', {
        type: 'button', class: value === current ? 'on' : null, 'aria-pressed': String(value === current), 'data-act': 'agent', 'data-group': group, 'data-value': value,
      }, text])]];
}

// The text to copy for the choice, and its warnings.
export function agentOf(model) {
  const { data, ui } = model;
  const { program, machine, project } = ui.agent;
  const every = project === 'all';
  const chosen = every ? data.names : [project];
  const listener = data.listener.on && data.listener.addresses.length > 0 ? data.listener : { on: false };
  const paths = data.paths !== null && typeof data.paths.nodePath === 'string' && typeof data.paths.binPath === 'string' ? data.paths : null;
  const text = chosen.length === 0 ? '' : agentText({
    program, machine, projects: chosen, every, listener, full: ui.full && machine === 'here' ? paths : null,
  });
  let warnings = [];
  if (machine === 'other' && !listener.on) warnings = chosen.map((name) => `${name} ${WORDS.warnings.notListening}`);
  else if (machine === 'other') warnings = [...(listener.tls ? [] : [WORDS.warnings.plain]), WORDS.warnings.token];
  return { text, warnings };
}

const clientState = (client) => {
  if (client.wrong > 0) return [WORDS.clientStates.wrong, 'down'];
  return client.connected ? [WORDS.clientStates.connected, 'up'] : [WORDS.clientStates.not, 'off'];
};

function networkPanel(data) {
  const { listener } = data;
  const c = WORDS.networkColumns;
  return panel('network', heading(WORDS.network, ['span', { class: 'mono' }, listener.addresses.join(', ')]),
    ['table', { class: 'net' },
      ['thead', ['tr', ...[c.address, c.program, c.state, c.last, c.calls, c.projects].map((label) => ['th', {}, label])]],
      ['tbody', ...listener.clients.map((client) => {
        const [text, kind] = clientState(client);
        return ['tr', { key: `${client.from} ${client.client}` },
          ['td', { class: 'mono' }, client.from], ['td', {}, client.client],
          ['td', { title: client.wrong > 0 ? String(client.wrong) : null }, ['span', { class: 'state' }, dot(kind), text]],
          ['td', {}, client.lastCall === null ? WORDS.never : clock(client.lastCall)],
          ['td', { class: 'n' }, String(client.calls)], ['td', {}, client.projects.join(', ')]];
      })]]);
}

// What Check shows: nothing before the click, then list_targets, then LIST and the time of the line that came after.
function checkOf({ data, ui }) {
  if (ui.check === null) return '';
  const found = ui.agent.project === 'all' ? [...data.lists.values()].sort((a, b) => b.ms - a.ms)[0] : data.lists.get(ui.agent.project);
  return found !== undefined && found.ms >= ui.check ? `${WORDS.check.done} ${found.time}` : WORDS.check.waiting;
}

// The file and the folder of the text, from the choice.
function factsOf(ui) {
  const f = WORDS.files;
  if (ui.agent.program === 'json') return [[WORDS.agents.file, f.own]];
  return [[WORDS.agents.file, f.claude], [WORDS.agents.folder, ui.agent.project === 'all' ? f.any : f.here]];
}

export function agents(model) {
  const { data, ui } = model;
  const a = WORDS.agents;
  const { text, warnings } = agentOf(model);
  return [
    title('agents'),
    panel('agent',
      ['div', { class: 'choices' },
        segment('program', a.program, [['claude', a.claude], ['json', a.json]], ui.agent.program),
        segment('machine', a.machine, [['here', a.here], ['other', a.other]], ui.agent.machine),
        segment('project', a.projects, [['all', a.all], ...data.names.map((name) => [name, name])], ui.agent.project)],
      ['div', { class: 'cmd' }, ['pre', {}, text], copyButton(ui, 'agent')],
      ['div', { class: 'acts' },
        ...factsOf(ui).map(([label, value]) => ['span', { class: 'fact', key: label }, ['span', { class: 'lbl' }, label], ['span', { class: 'mono' }, value]]),
        ...warnings.map((warning) => ['span', { class: 'warn', key: warning }, warning]),
        ['span', { class: 'seen', role: 'status' }, checkOf(model)],
        ['button', { type: 'button', class: 'quiet', 'data-act': 'check' }, a.check],
        ...(ui.agent.machine === 'here' && data.paths !== null ? [['button', {
          type: 'button', class: ui.full ? 'quiet on' : 'quiet', 'aria-pressed': String(ui.full), 'data-act': 'full',
        }, a.full]] : [])]),
    data.listener.on ? networkPanel(data) : null,
  ];
}

// -------------------------------------------------------------------------------------------------------------------- The page

const SCREEN_VIEWS = {
  overview, targets, logs, secrets, agents,
};

// The text that a copy button copies: the command of a record, the record, the text of Agents, or a command of a secret.
export function copyOf(model, what) {
  const { ui, data } = model;
  if (what === 'command') return shownRecord(model).command;
  if (what === 'json') return JSON.stringify(shownRecord(model), null, 2);
  if (what === 'agent') return agentOf(model).text;
  const row = secretRows(data).find((one) => one.key === ui.secret);
  return secretCommands(row)[what.slice('secret:'.length)];
}

// The whole page, as the children of its body.
export function page(model) {
  const { screen } = model.ui.route;
  return [['div', { class: 'app' },
    ['header', { class: 'top' }, ['span', { class: 'brand' }, WORDS.brand],
      ['nav', {}, ...SCREENS.map((name) => ['a', {
        href: `#/${name}`, class: name === screen ? 'on' : null, 'aria-current': name === screen ? 'page' : null,
      }, WORDS.menu[name]])]],
    ['main', {},
      model.ui.message === null ? null : ['div', { class: 'banner', role: 'status' }, WORDS.messages[model.ui.message]],
      ...SCREEN_VIEWS[screen](model)]]];
}
