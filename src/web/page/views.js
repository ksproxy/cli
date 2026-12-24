// The six screens, as pure functions: the model gives a tree of plain arrays (see dom.js), and nothing here touches a
// node, a timer or the network. The model is { data, ui, now }: data is the store of store.js, ui is what the person
// chose (see the top of run.js), now is the time in ms. All text of its own comes from words.js; everything else is data,
// and is only ever a text. No screen holds the connection of a target: the data has none, and its description stands.

import { agentText } from './agent-text.js';
import {
  HOUR_MS, bars, hourSeries, minuteSeries, peak, scaleOf,
} from './charts.js';
import { GROUPS, commandCopy, matchCommands } from './commands.js';
import { icon } from './icons.js';
import { jsonParts, jsonText } from './json-view.js';
import { segmentsOf } from './marks.js';
import {
  ALL_COLUMNS, TARGET_COLUMNS, dayOf, filterBox, filterGroup, kindTag, logBar, logTable, pauseButton, searchBox, shownRows, timeOf,
} from './log-table.js';
import { pageView, pager } from './pager.js';
import { groupKey, isOpen } from './panels.js';
import { prettyOf } from './pretty.js';
import { ruleParts } from './rule-parts.js';
import { forwardKey, rowKey, targetKey } from './store.js';
import { MAX_INPUT, fieldOf, tagOf, testable as testableKind, whyText } from './test-parts.js';
import { WORDS, counted } from './words.js';

export const SCREENS = ['overview', 'targets', 'logs', 'secrets', 'agents', 'commands'];
// The screens whose menu entry has an icon beside its word.
const MENU_ICONS = Object.freeze({ commands: 'terminal' });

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
const stat = (text, kind = '') => ['span', { class: kind === '' ? 'stat' : `stat ${kind}` }, text];

// The heading of a screen, with the counts after it: each is a number with its noun, in the muted colour, and a count that
// needs care is in colour only when it is above 0.
function title(screen, ...stats) {
  return ['div', { class: 'title' }, ['h1', {}, WORDS.menu[screen]], ...stats];
}

// The counts of the calls of Targets: how many, and how many were denied (red only above 0).
const callStats = (data) => {
  const { calls, denied } = totals(data);
  return [stat(counted(calls, 'call')), stat(`${denied} ${WORDS.denied}`, denied > 0 ? 'denied' : '')];
};

const panel = (name, ...children) => ['section', { class: `panel ${name}` }, ...children];
const heading = (text, ...more) => ['div', { class: 'head' }, ['h2', {}, text], ...more];
const legend = () => ['span', { class: 'legend' }, ['span', { class: 'ok' }, WORDS.allowed], ['span', { class: 'den' }, WORDS.denied]];

// The chart of the hours of a list of counts lines, and of its minutes.
// Only every 6th hour has its label: 24 of them do not fit in a narrow chart.
const hourLabel = (slot) => (new Date(slot.at).getHours() % 6 === 0 ? pad(new Date(slot.at).getHours()) : '');
const minuteLabel = (slot) => (new Date(slot.at).getMinutes() % 15 === 0 ? `${pad(new Date(slot.at).getHours())}:${pad(new Date(slot.at).getMinutes())}` : '');

// A button with the copy icon, or the icon of another name (a tick for a moment after the copy). The name and the tooltip are
// the label, so the button has a name for a screen reader: it shows only the icon.
function copyButton(ui, what, label = WORDS.copy, name = 'copy', shown = null, off = false) {
  return ['button', {
    type: 'button', class: 'copy iconbutton', 'data-act': 'copy', 'data-what': what, 'aria-label': label, title: label, disabled: off ? '' : null,
  }, ui.copied === what ? ['span', { class: 'tick' }, WORDS.copied] : icon(name), shown];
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

// A lane for each target, under the name of its project: its calls of the last ten minutes, on a scale that all lanes share.
// A target with no call in the ten minutes is one thin row, with a line in place of the chart.
function lanes(model) {
  const { data, now } = model;
  const found = data.names.map((project) => ({
    project,
    lanes: lineOf(data, project).targets.map(({ kind, name }) => ({
      kind, name, slots: minuteSeries([countsOf(data, project, kind, name).minutes], now, 10),
    })),
  })).filter((group) => group.lanes.length > 0);
  const scale = scaleOf(Math.max(0, ...found.flatMap((group) => group.lanes.map((one) => peak(one.slots)))));
  return panel('lanes', heading(WORDS.charts.ten, legend()),
    ...found.map(({ project, lanes: list }) => ['div', { class: 'lg', key: project },
      ['div', { class: 'lgh', title: project }, project],
      ...list.map(({ kind, name, slots }) => {
        const denied = sum(slots, 'denied');
        const calls = sum(slots, 'allowed') + denied;
        return ['div', { class: calls === 0 ? 'lane idle' : 'lane', key: targetKey(project, kind, name) },
          laneDot(stateOf(data, project, kind, name)),
          ['a', { href: linkOf(project, kind, name), class: 'name', title: `${project}/${name}` }, name],
          calls === 0 ? ['span', { class: 'flat' }] : bars(slots, scale, () => '', 'chart small'),
          ['span', { class: 'n den' }, denied === 0 ? '' : String(denied)],
          ['span', { class: 'n' }, String(calls)]];
      })]));
}

// The state of a target, or null while its line has not come.
const stateOf = (data, project, kind, name) => (data.targets.get(targetKey(project, kind, name)) ?? { state: null }).state;

// One project, in two lines of a grid that is the same for every project: its name (cut with an ellipsis, the whole name is
// the tooltip) and how many targets it has; then a dot for each target with the tooltip `name state` and its word.
const projectRow = (data, project) => {
  const line = lineOf(data, project);
  return ['div', { class: 'row pc', key: project },
    ['span', { class: 'name', title: project }, project],
    ['span', { class: 'cnt' }, counted(line.targets.length, 'target')],
    ['span', { class: 'dots' }, ...line.targets.map(({ kind, name }) => {
      const state = stateOf(data, project, kind, name);
      return ['span', { class: `dot ${state}`, title: state === null ? name : `${name} ${state}` }];
    })],
    ['span', { class: 'word' }, line.word]];
};

// The port forwards of every project: name, where it listens on this machine, and state.
function forwardRows(data) {
  return data.names.flatMap((project) => lineOf(data, project).forwards.map((name) => ({ project, name, line: data.forwards.get(forwardKey(project, name)) })))
    .filter(({ line }) => line !== undefined)
    .map(({ project, name, line }) => ['div', { class: 'row', key: forwardKey(project, name) },
      ['a', { href: linkOf(project, 'fwd', name), class: 'name' }, name],
      ['span', { class: 'mono' }, `127.0.0.1:${line.port}`],
      stateTree(line.state)]);
}

const clientRow = (client) => ['div', { class: 'row', key: `${client.from} ${client.client}` },
  ['span', { class: 'mono' }, client.from], ['span', {}, client.client], ['span', { class: 'n' }, String(client.calls)]];

// The log table of a screen, one page of it, and the pages under it.
function logPart(model, columns, view) {
  const like = (row) => likeOf(model.data, row.project, row.kind, row.target);
  return [logTable(view.rows, columns, model.ui.selected, model.data.nameWidth, model.now, like), pager(model, view, olderOf(model) !== null)];
}

// Projects (and port forwards and the listener) stand in the left column, the lanes and the log in the main area. On a
// narrow screen the grid puts Projects first, then the main area, then the rest.
export function overview(model) {
  const { data, ui } = model;
  const needed = needs(model);
  const forwards = forwardRows(data);
  const view = pageView(tableRows(model), ui);
  const side = [
    forwards.length === 0 ? null : panel('forwards', heading(WORDS.forwards), ...forwards),
    data.listener.on ? panel('listener', heading(WORDS.listener, ['span', { class: 'mono' }, data.listener.addresses.join(', ')]), ...data.listener.clients.map(clientRow)) : null,
  ];
  return [
    title('overview'),
    needed.length === 0 ? null : ['div', { class: 'needs' }, ...needed.map(([text, href], i) => ['a', { href, key: `${i} ${text}` }, text])],
    ['div', { class: 'cols split' },
      ['div', { class: 'a-list' }, panel('projects', heading(WORDS.projects), ...data.names.map((project) => projectRow(data, project)))],
      ['div', { class: 'a-main' }, lanes(model),
        panel('logs', heading(WORDS.menu.logs), logBar(model), ...logPart(model, ALL_COLUMNS, view))],
      side.every((one) => one === null) ? null : ['div', { class: 'a-side' }, ...side]],
  ];
}

// ------------------------------------------------------------------------------------------------------------------ Targets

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

function listItem({ project, kind, name, target }, chosen) {
  const state = target === undefined ? null : target.state;
  const on = chosen !== null && chosen.project === project && chosen.kind === kind && chosen.name === name;
  return ['a', {
    href: linkOf(project, kind, name), class: on ? 'item on' : 'item', key: targetKey(project, kind, name),
  }, dot(state), ['span', { class: 'name', title: name }, name], kindTag(kind, 'kindtag kind', target?.like)];
}

// The id of the part of a panel that folds.
const bodyId = (key) => `body-${key}`;

// The heading of a panel or of a group, as one button that folds it: the chevron (down when open, right when closed), the
// label and a count where there is one. aria-expanded says the state and aria-controls the body; data-act panel and the key
// say which one run.js changes.
function foldButton(ui, key, label, count = null, name = 'tlabel') {
  const open = isOpen(ui.panels, key, ui.phone);
  return ['button', {
    type: 'button', class: 'toggle', 'aria-expanded': String(open), 'aria-controls': bodyId(key), 'data-act': 'panel', 'data-panel': key,
  }, icon(open ? 'chevron' : 'right'), Array.isArray(label) ? label : ['span', { class: name }, label], count === null ? null : ['span', { class: 'cnt' }, count]];
}

// The part of a panel that folds: it stays in the page, hidden, so that aria-controls always finds it.
const foldBody = (ui, key, ...children) => ['div', { class: 'pbody', id: bodyId(key), hidden: isOpen(ui.panels, key, ui.phone) ? null : '' }, ...children];

// The rule as its parts, each a span with its class (plain, wild, rest, regex), with the spaces kept: the words that are plain
// and follow each other are one text, so a rule with no sign in it is one text.
function ruleText(text) {
  const runs = [];
  for (const { text: part, kind } of ruleParts(text)) {
    const last = runs[runs.length - 1];
    if (kind === 'plain' && last !== undefined && last.kind === 'plain') last.text += ` ${part}`;
    else runs.push({ text: runs.length === 0 ? part : ` ${part}`, kind });
  }
  return runs.map(({ text: run, kind }) => ['span', { class: kind }, run]);
}

// One rule, whole (it wraps and is never cut), as a button: data-rule is its place, allow[0] or block[2]. A target of a kind that
// the page cannot test (testableKind) shows it as plain text, in the same place and look, with no button.
const ruleItem = (side, text, i, canTest) => {
  const parts = [['span', { class: 'rid' }, `[${i}]`], ['span', { class: 'rtext' }, ...ruleText(text)]];
  return ['li', { key: `${side}[${i}]` }, canTest
    ? ['button', { type: 'button', class: 'rulebtn', 'data-act': 'rule', 'data-rule': `${side}[${i}]` }, ...parts]
    : ['div', { class: 'rulebtn plain' }, ...parts]];
};

// A block of the Rules panel: its heading is the toggle with the word and the number of rules, and the rules. A list that is
// the one word any (every call is allowed) shows one line in place of the rules. No rule shows nothing under the heading.
function ruleBlock(ui, side, label, list, canTest, ...after) {
  const everything = side === 'allow' && list.length === 1 && list[0] === 'any';
  return ['div', { class: `rblock ${side}`, key: side },
    ['h3', {}, foldButton(ui, side, label, everything ? null : String(list.length), 'rlabel')],
    foldBody(ui, side, everything ? ['p', { class: 'every' }, WORDS.everything] : ['ul', { class: 'rl' }, ...list.map((text, i) => ruleItem(side, text, i, canTest))]),
    ...after];
}

// The links under Block: the calls that no rule explains, which open Logs on the denied calls of the target (data-act
// rule-denied; the Name cell of the log is PROJECT/TARGET). They have no number.
const ruleLinks = ({ project, name }) => ['div', { class: 'rlinks' }, ...[['noRule', WORDS.why.noRule], ['check', WORDS.why.builtIn]].map(([id, why]) => ['a', {
  href: '#/logs', class: 'rlink', title: why, 'data-act': 'rule-denied', 'data-project': project, 'data-name': `${project}/${name}`, key: id,
}, WORDS.ruleLinks[id]])];

// The Rules panel: Allow and Block, each folding by its own heading, and the whole panel folds by its heading.
function rulesPanel(ui, chosen, target) {
  const rules = target === undefined ? null : target.rules;
  // A list that the page cannot read (a file that is not valid) shows no block, only the links.
  return panel('rules', ['div', { class: 'head' }, ['h2', {}, foldButton(ui, 'rules', WORDS.rules)]],
    foldBody(ui, 'rules', ...(rules === null ? [ruleLinks(chosen)] : [ruleBlock(ui, 'allow', WORDS.ruleBlocks.allow, rules.allow, testableKind(chosen.kind, target.like)),
      ruleBlock(ui, 'block', WORDS.ruleBlocks.block, rules.block, testableKind(chosen.kind, target.like), ruleLinks(chosen))])));
}

const settingRows = (target) => (target === undefined ? [] : target.fields.map((field) => ['div', { class: 'row', key: field.name },
  ['span', {}, field.name], ['span', { class: 'mono' }, field.value]]));

// The tree of the JSON view of a target (null when the target has none, or is not in the data).
const treeOf = (target) => (target === undefined ? null : target.json);

// The Settings panel: a header of one row, the title at the left and the switch Table | JSON at the right (aria-pressed tells
// the choice), with the copy icon in JSON mode only; then the rows, or the tree as the dark code block of the popup with the
// legend under it. Hiding was done by the server: the page draws what the tree holds.
function settingsPanel(ui, target) {
  const json = ui.settingsView === 'json';
  const button = ([value, text]) => ['button', {
    type: 'button', class: ui.settingsView === value ? 'on' : null, 'aria-pressed': String(ui.settingsView === value), 'data-act': 'settings-view', 'data-value': value,
  }, text];
  const tools = ['div', { class: 'swtools' },
    ['div', { class: 'seg', role: 'group', 'aria-label': WORDS.settings }, ...Object.entries(WORDS.settingsView).map(button)],
    json ? copyButton(ui, 'settings-json', WORDS.copyJson) : null];
  const open = isOpen(ui.panels, 'settings', ui.phone);
  const head = ['div', { class: 'head tools' }, ['h2', {}, foldButton(ui, 'settings', WORDS.settings)], open ? tools : null];
  if (!json) return panel('settings', head, foldBody(ui, 'settings', ...settingRows(target)));
  const parts = jsonParts(treeOf(target)).map(([text, kind]) => (kind === null ? text : ['span', { class: kind }, text]));
  return panel('settings', head, foldBody(ui, 'settings', ['div', { class: 'cmd json' }, ['pre', {}, ...parts]],
    ['div', { class: 'jsleg' }, ['span', { class: 'hid' }, `"${WORDS.hidden}"`], ` = ${WORDS.notShown}`]));
}

// The names of the secrets that a target uses.
const secretNames = (data, project, kind, name) => secretRows(data)
  .filter((row) => row.uses.some((use) => use.project === project && use.kind === kind && use.name === name))
  .map((row) => ['div', { class: 'row', key: row.key }, icon('key'), ['a', { href: '#/secrets' }, row.name]]);

// The target that is chosen: the one of the address, or else the first of the list; null when the list is empty.
export function chosenOf(model) {
  const { route } = model.ui;
  if (route.name !== null) return { project: route.project, kind: route.kind, name: route.name };
  const [first = null] = targetList(model).flatMap((group) => [...group.items, ...group.forwards]);
  return first;
}

// The main area of a target: its header (name, kind, state, since, description), the calls of each hour and its log with its
// pages. The rules and the settings are in the left column, under the list (targetSide).
function targetMain(model, chosen) {
  const { data } = model;
  const { project, kind, name } = chosen;
  const isForward = kind === 'fwd';
  const found = isForward ? data.forwards.get(forwardKey(project, name)) : data.targets.get(targetKey(project, kind, name));
  const slots = hourSeries([countsOf(data, project, kind, name).hours], model.now);
  const view = pageView(tableRows(model), model.ui);
  const head = heading(`${project}/${name}`, kindTag(kind, 'kindtag kind', found?.like), stateTree(found === undefined ? null : found.state),
    ['span', { class: 'since' }, found === undefined || isForward ? '' : clock(found.since)]);
  return ['div', { class: 'a-main' },
    panel('target', head,
      found === undefined || !found.description ? null : ['p', { class: 'desc' }, found.description],
      isForward && found !== undefined ? ['p', { class: 'mono' }, `127.0.0.1:${found.port}`] : null),
    isForward ? null : panel('hours', heading(WORDS.charts.hour, legend()), bars(slots, scaleOf(peak(slots)), hourLabel)),
    panel('logs', heading(WORDS.menu.logs, pauseButton(data)), ...logPart(model, TARGET_COLUMNS, view))];
}

// Under the list: the rules and the settings of the target, and the secrets that it uses.
function targetSide(model, chosen) {
  const { data, ui } = model;
  const { project, kind, name } = chosen;
  if (kind === 'fwd') return null;
  const found = data.targets.get(targetKey(project, kind, name));
  const secretList = secretNames(data, project, kind, name);
  return ['div', { class: 'a-side' },
    rulesPanel(ui, chosen, found),
    settingsPanel(ui, found),
    secretList.length === 0 ? null : panel('secrets', ['div', { class: 'head' }, ['h2', {}, foldButton(ui, 'secrets', WORDS.secretsOf)]], foldBody(ui, 'secrets', ...secretList))];
}

// The heading of Targets: how many targets are up and down, how many projects, and the calls of the last 24 hours.
function targetStats(data) {
  const [up, down] = ['up', 'down'].map((state) => [...data.targets.values()].filter((target) => target.state === state).length);
  return [
    ['span', { class: up > 0 ? 'stat flag up' : 'stat flag' }, dot(up > 0 ? 'up' : 'off'), `${up} ${WORDS.states.up}`],
    ['span', { class: down > 0 ? 'stat flag down' : 'stat flag' }, dot(down > 0 ? 'down' : 'off'), `${down} ${WORDS.states.down}`],
    stat(counted(data.names.length, 'project')),
    ...callStats(data),
  ];
}

// The left column holds the search, the list and, under it, the rules and settings of the chosen target; the main area holds
// the target. On a narrow screen: the list, then the main area, then the rules and settings.
export function targets(model) {
  const { data, ui } = model;
  const groups = targetList(model);
  const chosen = chosenOf(model);
  return [
    title('targets', ...targetStats(data)),
    ['div', { class: 'cols split' },
      ['div', { class: 'a-list list' }, searchBox('targets', ui.search.targets),
        ...groups.filter((group) => group.items.length > 0).map((group) => ['div', { class: 'grp', key: `h ${group.project}` },
          ['h3', {}, foldButton(ui, groupKey(group.project), ['span', { class: 'gname', title: group.project }, group.project], counted(group.items.length, 'target'))],
          foldBody(ui, groupKey(group.project), ...group.items.map((item) => listItem(item, chosen)))]),
        ...(groups.some((group) => group.forwards.length > 0) ? [['h3', { key: 'h forwards' }, ['span', { class: 'gname' }, WORDS.forwards]]] : []),
        ...groups.flatMap((group) => group.forwards.map((item) => listItem(item, chosen)))],
      chosen === null ? null : targetMain(model, chosen),
      chosen === null ? null : targetSide(model, chosen)],
  ];
}

// ---------------------------------------------------------------------------------------------------------------------- Logs

// The rows that the log table of the screen holds, after its search and filters: on a target, the calls of that target, and
// no search or filter; elsewhere all rows that pass. Every page of the table is a part of these.
export function tableRows(model) {
  const { data, ui } = model;
  if (ui.route.screen !== 'targets') return shownRows(data.rows, ui);
  const chosen = chosenOf(model);
  return chosen === null ? [] : shownRows(data.rows, NO_FILTERS, chosen);
}

// The place of the oldest row that the next page reads before: of the project that is chosen, or of the oldest row (of the
// target on its screen). Null when no row is there, or when that project has no older lines.
export function olderOf(model) {
  const { data, ui } = model;
  const chosen = ui.route.screen === 'targets' ? chosenOf(model) : null;
  const rows = chosen === null
    ? data.rows.filter((row) => ui.filters.project === '' || row.project === ui.filters.project)
    : shownRows(data.rows, NO_FILTERS, chosen);
  const last = rows[rows.length - 1];
  return last === undefined || data.noOlder.has(last.project) ? null : { project: last.project, at: last.at };
}

// The size of the output of a call: out 37B, err 0B; null when the record has neither.
const bytesOf = (detail) => {
  const out = detail.stdoutBytes;
  const err = detail.stderrBytes;
  return out === undefined && err === undefined ? null : `${WORDS.bytes.out} ${out ?? 0}B, ${WORDS.bytes.err} ${err ?? 0}B`;
};

// The rows of one record under its command: only those it has. line, when there is one, is the rule line: it stands under the
// Reason row, or first when there is none.
function detailRows(record, line) {
  const { detail } = record;
  const reviewer = detail.review === undefined ? null : `${detail.review.certainty}: ${detail.review.reason}`;
  const rows = [
    [WORDS.detail.rule, detail.rule ?? null],
    [WORDS.detail.size, bytesOf(detail)],
    [WORDS.detail.reason, detail.reason ?? detail.short ?? null],
    [WORDS.detail.reviewer, reviewer],
    [WORDS.detail.from, detail.from ?? null],
  ].filter(([, value]) => value !== null).map(([label, value]) => ['div', { class: 'row', key: label }, ['span', {}, label], ['span', { class: 'mono' }, value]]);
  // (No Reason row is -1: the line goes in at 0.)
  if (line !== null) rows.splice(rows.findIndex((row) => row[1].key === WORDS.detail.reason) + 1, 0, line);
  return rows;
}

// The record that the popup shows: the whole record when the page has read it, else, at once and when the server has none,
// the cells of the line that was opened, with no more fields. Null when no line is open (or the line is gone).
export function shownRecord(model) {
  const { ui, data } = model;
  if (ui.selected === null) return null;
  if (ui.record !== null) return ui.record;
  const row = data.rows.find((one) => rowKey(one) === ui.selected);
  return row === undefined ? null : { ...row, detail: {} };
}

// The command as the popup shows it: as it was run, with its marks, when the line test gave marks (Pretty would move them);
// else laid out when Pretty is on and there is something to lay out, else as it was run. The last result is kept for the same
// command and kind, since a draw asks again and again while the popup is open.
let laidOut = { command: null, kind: null, pretty: null };
function shownCommand(model, record) {
  const { ui } = model;
  const marked = lineMarks(model);
  if (marked !== null) return { changed: false, text: marked.text, marks: marked.marks };
  if (laidOut.command !== record.command || laidOut.kind !== record.kind) laidOut = { command: record.command, kind: record.kind, pretty: prettyOf(record.command, record.kind) };
  const { pretty } = laidOut;
  return { changed: pretty.changed, text: ui.pretty && pretty.changed ? pretty.text : record.command, marks: null };
}

// The class of a piece of text that marks cover (the look B of the design): a red box for what was refused, a red underline for
// what a block rule matched, a green underline for what matched, and, for a group of a regex rule, the colour of its number
// (six colours, then again) on a tinted ground. The shape differs as the colour does, so a colour is never the only sign.
function markClass({ roles, g }) {
  if (roles.includes('refuse')) return 'hl x';
  if (roles.includes('block')) return 'hl b';
  return g === null ? 'hl m' : `hl m g${((g - 1) % 6) + 1}`;
}

// The children of a text with marks: the text between marks as it is, each marked piece as a span with its class.
const markedParts = (text, marks) => segmentsOf(text, marks).map((piece) => (piece.roles.length === 0 ? piece.text : ['span', { class: markClass(piece) }, piece.text]));

// The answer of the line test of the line that is open, when it has marks and the text that they point into; else null. An
// answer of another line (the popup was closed, or another line was opened) is not its answer.
const lineAnswer = ({ ui }) => (ui.selected !== null && ui.lineMark.at === ui.selected ? ui.lineMark.answer : null);
export function lineMarks(model) {
  const answer = lineAnswer(model);
  return answer !== null && answer.marks !== null && answer.text !== null ? answer : null;
}

// The dark block: the command as shown, and at its right edge, in one column, the Pretty toggle (only when it would change
// the text; aria-pressed tells the state, the name stays the same) and the copy icon, which copies what is shown.
function commandBlock(model, record) {
  const { ui } = model;
  const { changed, text, marks } = shownCommand(model, record);
  const toggle = ['button', {
    type: 'button', class: 'pretty iconbutton', 'data-act': 'pretty', 'aria-pressed': String(ui.pretty), 'aria-label': WORDS.pretty, title: ui.pretty ? WORDS.pretty : WORDS.asRun,
  }, icon('lines')];
  return ['div', { class: 'cmd' }, ['pre', {}, ...(marks === null ? [text] : markedParts(text, marks))],
    ['div', { class: 'cmd-tools' }, changed ? toggle : null, copyButton(ui, 'command', WORDS.copyShown)]];
}

// The info icon, 44 by 44 px, with the short reason as its name and tooltip only: a click shows nothing more.
const infoButton = (text) => ['button', {
  type: 'button', class: 'infobtn', 'aria-label': text, title: text,
}, icon('info', 24)];

// The record with the ms of its line: the record of the server has the cells only, so the ms is that of the row that was opened.
function timedRecord({ data, ui }, record) {
  const row = data.rows.find((one) => rowKey(one) === ui.selected);
  return { ms: record.ms ?? (row === undefined ? null : row.ms), time: record.time };
}

// Whether a record can be tested: its line has the version of the rules it was decided by, and a command, a target and a kind that the page can test.
// like of the target line of a record or of a test, for a target of an own kind.
const likeOf = (data, project, kind, name) => data.targets.get(targetKey(project, kind, name))?.like;
const testable = (data, record) => typeof record.detail.rulesVersion === 'string' && record.command !== '' && record.target !== ''
  && testableKind(record.kind, likeOf(data, record.project, record.kind, record.target));

// The rule line of a record that has the version of its rules: the place that decided (allow[3]) and, when the line test has
// answered with the time of those rules, that time (17 Dec 14:02); then, when the answer has no marks and says why, the info
// icon with the short reason as its tooltip, and, for a target that is not open, that reason as a line under it. Null for a line with no version (an old line).
function ruleLine(model, record) {
  const { now } = model;
  if (typeof record.detail.rulesVersion !== 'string') return null;
  const answer = lineAnswer(model);
  const ruleAt = record.detail.ruleAt ?? (answer === null ? null : answer.ruleAt);
  if (ruleAt === null) return null;
  const since = answer === null || answer.ts === null ? { full: null } : sinceOf(answer.ts, now);
  const why = answer === null || answer.marks !== null ? null : whyText(answer.why, record.target);
  return ['div', { class: 'reasonline', key: 'ruleline' },
    ['div', { class: 'ruleline' }, ['span', { class: 'note' }, `${tagOf(ruleAt)}${since.full === null ? '' : ` \u00B7 ${since.text}`}`], why === null ? null : infoButton(why)],
    answer !== null && answer.marks === null && answer.why === 'closed' ? ['span', { class: 'infotip' }, `${record.target} ${WORDS.notHighlightedWhy.closed}`] : null];
}

// The detail of one line, on every screen with the log table: a popup (a native dialog that run.js opens with showModal when
// there is a record). Its head holds the status, the duration, the time, the flask button that tests the call (only for a line
// that has the version of its rules) and the close button; then the kind and the name; the dark block holds the command and
// nothing else (with its copy button; the marks of the line test are drawn on it); below it, a label and a value for each field,
// the rule line under the reason; and the button that copies the record as JSON. A line with no command (UP, OPENING, READY) has no
// empty block.
function popup(model) {
  const record = shownRecord(model);
  return ['dialog', {
    class: 'popup', 'data-popup': '', 'data-act': 'backdrop', 'aria-labelledby': 'popup-title',
  }, ...(record === null ? [] : [
    ['div', { class: 'popup-head' },
      ['span', { class: `status ${record.color}` }, record.status], ['span', { class: 'mono' }, record.duration], ['span', { class: 'since' }, timeOf(timedRecord(model, record), model.now)],
      testable(model.data, record) ? ['button', {
        type: 'button', class: 'iconbutton testthis', 'data-act': 'test-this', 'aria-label': WORDS.testThis, title: WORDS.testThis,
      }, icon('flask')] : null,
      ['button', {
        type: 'button', class: 'iconbutton close', 'data-act': 'close', 'aria-label': WORDS.close, title: WORDS.close,
      }, icon('cross')]],
    ['div', { class: 'popup-body' },
      ['h2', { id: 'popup-title', class: 'popup-title' }, kindTag(record.kind, 'kindtag kind', likeOf(model.data, record.project, record.kind, record.target)), ['span', { class: 'name' }, record.name]],
      record.command === '' ? null : commandBlock(model, record),
      ...detailRows(record, ruleLine(model, record)),
      copyButton(model.ui, 'json', WORDS.copyJson, 'braces', WORDS.agents.json, model.ui.record === null)]])];
}

// ------------------------------------------------------------------------------------------------------------ The test popup

// The verdicts: the class of the pill and its icon.
const PILLS = { allowed: ['ok', 'check'], refused: ['no', 'cross'], reviewer: ['rv', 'pause'] };

// The text of a rule of the target of the test (allow[2], block[0]), or null.
function ruleTextOf(model, id) {
  const { data, ui } = model;
  const { project, kind, name } = ui.test;
  const target = data.targets.get(targetKey(project, kind, name));
  const found = /^(allow|block)\[(\d+)\]$/.exec(id);
  if (target === undefined || target.rules === null || found === null) return null;
  return target.rules[found[1]][Number(found[2])] ?? null;
}

// A rule line of the box under the input: its place and its text, in the parts of the Rules panel.
const ruleBox = (id, text) => ['div', { class: 'rline', key: id }, ['span', { class: 'rid' }, id], ['div', { class: 'hl-rule' }, ...ruleText(text)]];

// The legend of the marks, or the info icon when this kind has none.
function marksLegend(test, answer) {
  if (answer.marks !== null) {
    return ['div', { class: 'legend2' }, ['span', {}, ['span', { class: 'sw-m' }, 'ab'], ' ', WORDS.legend.matched], ['span', {}, ['span', { class: 'sw-x' }, 'ab'], ' ', WORDS.legend.refused]];
  }
  const why = whyText(answer.why, test.name);
  return ['div', { class: 'legend2' }, why === null ? null : infoButton(why)];
}

// The chips of the examples: a click fills the field with the text and tests it.
const chips = (group, texts, ok) => texts.map((text, i) => ['button', {
  type: 'button', class: `xchip ${ok ? 'ok' : 'no'}`, 'data-act': 'example', 'data-value': text, key: `${group} ${i}`,
}, icon(ok ? 'check' : 'cross'), text]);
const exampleGroups = (examples) => (examples === null ? [] : [['allowed', true], ['refused', false]].filter(([name]) => examples[name].length > 0)
  .map(([name, ok]) => ['div', { class: 'exgroup', key: name }, ['h3', {}, WORDS.verdicts[name]], ...chips(name, examples[name], ok)]));

// The part of the popup that comes of an answer: the verdict with its tag and reason, the input with its marks, the rules, the
// legend. The input is drawn from the text of the answer, which the marks point into (not from the field, which may have moved on).
function answerParts(model, answer) {
  const { test } = model.ui;
  const [pill, mark] = PILLS[answer.verdict];
  const tag = tagOf(answer.ruleAt);
  const shown = answer.text === null ? test.asked : answer.text;
  const pinned = test.rule === null || test.rule === answer.ruleAt ? null : ruleTextOf(model, test.rule);
  return [
    ['div', { class: 'verdict', role: 'status' },
      ['span', { class: `vpill ${pill}` }, icon(mark), WORDS.verdicts[answer.verdict]],
      tag === null ? null : ['span', { class: 'tag' }, tag],
      // Only the reason of a check is a text of its own: the pill, the tag and the marks say the rest.
      answer.reason === null || answer.ruleAt === null || !answer.ruleAt.startsWith('check') ? null : ['span', { class: 'why' }, answer.reason]],
    ['div', { class: 'hlbox' }, ['div', { class: 'hl-in' }, ...(answer.marks === null ? [shown] : markedParts(shown, answer.marks))],
      ...(answer.rule === null || answer.ruleAt === null ? [] : [['hr', { class: 'sep' }], ruleBox(answer.ruleAt, answer.rule)]),
      ...(pinned === null ? [] : [['hr', { class: 'sep' }], ruleBox(test.rule, pinned)])],
    marksLegend(test, answer)];
}

// The popup of the test of a rule or of a call: the field with the label of the kind, the answer (or the word Unavailable), and
// the examples. Nothing in it is a sentence of the page: the reason and the rule come from the answer, the rest are fixed words.
function testPopup(model) {
  const { test } = model.ui;
  const { answer } = test;
  const near = test.input.length >= MAX_INPUT * 0.9;
  return ['dialog', {
    class: 'popup', 'data-test': '', 'data-act': 'backdrop-test', 'aria-labelledby': 'test-title',
  }, ...(!test.open ? [] : [
    ['div', { class: 'popup-head' },
      ['h2', { id: 'test-title' }, kindTag(test.kind, 'kindtag kind', likeOf(model.data, test.project, test.kind, test.name)), ['span', {}, WORDS.test], ['span', { class: 'name' }, test.name]],
      ['button', {
        type: 'button', class: 'iconbutton close', 'data-act': 'close-test', 'aria-label': WORDS.close, title: WORDS.close,
      }, icon('cross')]],
    ['div', { class: 'popup-body' }, ['div', { class: 'pvbody' },
      test.rule === null || answer === null || answer.ruleAt === null || test.rule === answer.ruleAt ? null : ['p', { class: 'pinnote' }, `${tagOf(answer.ruleAt)} ${WORDS.pin.decides}`],
      ['div', { class: 'inwrap' },
        ['label', { for: 'test-in' }, fieldOf(test.kind)],
        ['input', {
          type: 'text', id: 'test-in', class: 'mono', maxlength: MAX_INPUT, autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', 'data-act': 'test-input', 'data-autofocus': '', value: test.input,
        }],
        ['span', { class: near ? 'counter near' : 'counter' }, near ? `${test.input.length} / ${MAX_INPUT}` : '']],
      test.state === null ? null : ['div', { class: 'verdict', role: 'status' }, ['span', { class: 'why muted' }, WORDS.unavailable]],
      ...(answer === null ? [] : answerParts(model, answer)),
      ...exampleGroups(test.examples)]]])];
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
  const view = pageView(tableRows(model), model.ui);
  return [
    title('logs'),
    panel('logs', logBar(model), ...logPart(model, ALL_COLUMNS, view)),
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
        env: item.env === true,
        file: item.file === true,
        source: item.env === true ? item.source ?? 'env' : (line.known ? item.source : null),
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
  // A variable of "from": "env" is set where start runs, not in the store.
  return {
    set: row.env === true ? null : `ksproxy secrets set ${row.name}${row.file === true ? ' --from-file PATH' : ''}`,
    reconnect: use === undefined ? null : `ksproxy reconnect ${project}${use.name}`,
    forget: row.env === true ? null : `ksproxy secrets forget ${row.name}`,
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

// A time of a file as this machine reads it: 15 Dec 14:03, with the year (15 Dec 2025 14:03) only when it is not this year;
// and the whole time as the text of the tooltip. An empty text stays empty, and a text that is no time stays as it is.
export function sinceOf(text, now) {
  const raw = text ?? '';
  const ms = Date.parse(raw);
  if (Number.isNaN(ms)) return { text: raw, full: null };
  const d = new Date(ms);
  const full = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  return { text: `${dayOf(d, now)} ${pad(d.getHours())}:${pad(d.getMinutes())}`, full };
}

export function secrets(model) {
  const { data, ui } = model;
  const all = secretRows(data);
  const rows = shownSecrets(all, ui);
  const missing = all.filter((row) => row.state === WORDS.secret.missing).length;
  const c = WORDS.secretColumns;
  return [
    title('secrets', stat(counted(all.length, 'secret')), missing === 0 ? null : stat(`${missing} ${WORDS.secret.missing}`, 'denied')),
    panel('table',
      ['div', { class: 'bar' }, searchBox('secrets', ui.search.secrets),
        filterGroup(filterBox(model, 'secret-state'), filterBox(model, 'secret-project'))],
      ['div', { class: 'logbox fit' }, ['table', { class: 'secrets' },
        ['thead', ['tr', ...[c.name, c.state, c.source, c.since, c.usedBy].map((label) => ['th', {}, label])]],
        ['tbody', ...rows.map((row) => [row, sinceOf(row.since, model.now)]).map(([row, since]) => ['tr', { key: row.key, class: row.key === ui.secret ? 'sel' : null, 'data-act': 'secret', 'data-key': row.key, tabindex: 0 },
          ['td', { class: 'mono' }, row.name], ['td', {}, ['span', { class: 'state' }, dot(STATE_DOTS.get(row.state) ?? 'off'), stateWord(row)]], ['td', {}, WORDS.sources[row.source] ?? ''],
          ['td', { title: since.full }, since.text], ['td', {}, row.uses.map((use) => `${use.project}/${use.name}`).join(', ')]])]],
      rows.length === 0 ? ['div', { class: 'empty' }, WORDS.noSecrets] : null]),
    secretPanel(model, all),
  ];
}

// --------------------------------------------------------------------------------------------------------------------- Agents

// The choices of the Agents screen: the program, the machine, and the projects (all, or one).
function segment(group, label, options, current) {
  return ['div', { class: 'choice', key: group }, ['span', { class: 'lbl' }, label],
    ['div', { class: 'seg', role: 'group', 'aria-label': label },
      ...options.map(([value, text, state]) => ['button', {
        type: 'button', class: value === current ? 'on' : null, 'aria-pressed': String(value === current), 'data-act': 'agent', 'data-group': group, 'data-value': value,
      }, state === undefined ? null : dot(state), text])]];
}

// The text to copy for the choice, and its warnings.
export function agentOf(model) {
  const { data, ui } = model;
  const { program, machine, project } = ui.agent;
  const every = project === 'all';
  const chosen = every ? data.names : [project];
  const listener = data.listener.on && data.listener.addresses.length > 0 ? data.listener : { on: false };
  const paths = data.paths !== null && typeof data.paths.nodePath === 'string' && (typeof data.paths.binPath === 'string' || data.paths.binPath === null) ? data.paths : null;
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

// The file and the folder of the text, from the choice.
function factsOf(ui) {
  const f = WORDS.files;
  if (ui.agent.program === 'json') return [[WORDS.agents.file, f.own]];
  return [[WORDS.agents.file, f.claude], [WORDS.agents.folder, ui.agent.project === 'all' ? f.any : f.here]];
}

// A switch (role switch): a track with a knob, on or off, and its name.
const switchOf = (on, label, act) => ['button', {
  type: 'button', class: 'switch', role: 'switch', 'aria-checked': String(on), 'data-act': act,
}, ['span', { class: 'track' }, ['span', { class: 'knob' }]], label];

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
        segment('project', a.projects, [['all', a.all], ...data.names.map((name) => [name, name, lineOf(data, name).own ? 'up' : 'off'])], ui.agent.project)],
      ['div', { class: 'cmd' }, ['pre', {}, text], copyButton(ui, 'agent')],
      ['div', { class: 'acts' },
        ...factsOf(ui).map(([label, value]) => ['span', { class: 'fact', key: label }, ['span', { class: 'lbl' }, label], ['span', { class: 'mono' }, value]]),
        ...warnings.map((warning) => ['span', { class: 'warn', key: warning }, warning]),
        ['div', { class: 'tools' },
          ...(ui.agent.machine === 'here' && data.paths !== null ? [switchOf(ui.full, a.full, 'full')] : [])]]),
    data.listener.on ? networkPanel(data) : null,
  ];
}

// -------------------------------------------------------------------------------------------------------------------- The page

// ------------------------------------------------------------------------------------------------------------------ Commands

// One kind of the table of a command: its flag (or name), its icon with its label, and a short phrase.
const kindRow = (row) => ['tr', { key: row.flag }, ['td', { class: 'flag' }, row.flag], ['td', {}, kindTag(row.label)], ['td', { class: 'for' }, row.what]];

function kindTable(kinds) {
  const heads = [kinds.head === 'flag' ? WORDS.commands.flag : WORDS.columns.name, WORDS.columns.kind, WORDS.commands.purpose];
  return ['table', { class: 'kinds' }, ['thead', ['tr', ...heads.map((text) => ['th', {}, text])]], ['tbody', ...kinds.rows.map(kindRow)]];
}

// The fields that a log format takes, and the word json.
const fieldRow = ({ fields, word }) => ['div', { class: 'row fields' }, ['span', { class: 'flag' }, WORDS.commands.fields],
  ...[...fields.map((name) => `{${name}}`), word].map((text) => ['span', { class: 'mono chip', key: text }, text])];

const sub = (text) => ['p', { class: 'sub' }, text];
const codeBlock = (ui, what, text) => ['div', { class: 'cmd', key: what }, ['pre', {}, text], copyButton(ui, what, `${WORDS.copy}: ${text}`)];

// One command: its name, its sentence, its syntax, its options, its kinds or fields, and its examples, each to copy. An option whose
// sentence was shown already on this screen (by an option before it) shows only its flag: seen holds the sentences shown.
function commandSection(ui, one, seen) {
  return ['section', { class: 'panel command', key: one.id },
    ['div', { class: 'head' }, ['h3', {}, one.name]],
    ['p', { class: 'what' }, one.what],
    sub(WORDS.commands.syntax), codeBlock(ui, `cmd:${one.id}`, one.syntax),
    one.options.length === 0 ? null : sub(WORDS.commands.options),
    ...one.options.map((o) => {
      const again = seen.has(o.what);
      seen.add(o.what);
      return ['div', { class: 'row', key: o.flag }, ['span', { class: 'mono flag' }, o.flag], again ? null : ['span', { class: 'text' }, o.what]];
    }),
    one.kinds === null ? null : kindTable(one.kinds),
    one.formats === null ? null : fieldRow(one.formats),
    sub(WORDS.commands.examples),
    ...one.examples.map((example, i) => codeBlock(ui, `cmd:${one.id}:${i}`, example.text))];
}

// Every command that the filter keeps, one section each, under the heading of its group; the count in the heading is the
// number of commands that stay. Read only: a button copies a text, and nothing is ever run.
export function commands({ ui }) {
  const shown = matchCommands(ui.search.commands);
  const seen = new Set();
  return [
    title('commands', stat(counted(shown.length, 'command'))),
    panel('table', ['div', { class: 'bar' }, searchBox('commands', ui.search.commands, WORDS.commands.filter)]),
    shown.length === 0 ? ['div', { class: 'empty', key: 'none' }, WORDS.noCommands] : null,
    ...GROUPS.map((group) => [group, shown.filter((one) => one.group === group)]).filter(([, list]) => list.length > 0)
      .map(([group, list]) => ['div', { class: 'cmdgroup', key: group }, ['h2', { class: 'group' }, group], ...list.map((one) => commandSection(ui, one, seen))])];
}

const SCREEN_VIEWS = {
  overview, targets, logs, secrets, agents, commands,
};

// The text that a copy button copies: the command of a record, the record, the text of Agents, a command of a secret, or the syntax or an example of a command.
export function copyOf(model, what) {
  const { ui, data } = model;
  if (what === 'command') return shownCommand(model, shownRecord(model)).text;
  if (what === 'json') return JSON.stringify(shownRecord(model), null, 2);
  if (what === 'agent') return agentOf(model).text;
  if (what === 'settings-json') {
    const { project, kind, name } = chosenOf(model);
    return jsonText(treeOf(data.targets.get(targetKey(project, kind, name))));
  }
  if (what.startsWith('cmd:')) return commandCopy(what);
  const row = secretRows(data).find((one) => one.key === ui.secret);
  return secretCommands(row)[what.slice('secret:'.length)];
}

// The classes of a menu entry: on for the screen shown, ico for an entry with an icon.
const menuClass = (name, screen) => [name === screen ? 'on' : '', Object.hasOwn(MENU_ICONS, name) ? 'ico' : ''].filter(Boolean).join(' ') || null;

const THEME_ICONS = Object.freeze({ system: 'monitor', light: 'sun', dark: 'moon' });

// The whole page, as the children of its body.
export function page(model) {
  const { screen } = model.ui.route;
  return [['div', { class: 'app' },
    ['header', { class: 'top' }, ['span', { class: 'brand' }, WORDS.brand],
      ['nav', {}, ...SCREENS.map((name) => ['a', {
        href: `#/${name}`, class: menuClass(name, screen), 'aria-current': name === screen ? 'page' : null,
      }, ...(Object.hasOwn(MENU_ICONS, name) ? [icon(MENU_ICONS[name])] : []), WORDS.menu[name]])],
      ['button', {
        type: 'button', class: 'iconbutton theme', 'data-act': 'theme', 'aria-label': `${WORDS.theme}: ${WORDS.themes[model.ui.theme]}`, title: `${WORDS.theme}: ${WORDS.themes[model.ui.theme]}`,
      }, icon(THEME_ICONS[model.ui.theme])]],
    ['main', {},
      model.ui.message === null ? null : ['div', { class: 'banner', role: 'status' }, WORDS.messages[model.ui.message]],
      ...SCREEN_VIEWS[screen](model)]],
    popup(model), testPopup(model)];
}
