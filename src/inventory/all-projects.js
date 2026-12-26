import crypto from 'node:crypto';
import path from 'node:path';
import { NAME_RE } from './checks.js';
import { KINDS, kindByKey, kindByTool } from '../kinds/index.js';
import { kindsOf, kindsOfSession, ownNameOfTool } from '../kinds/own.js';
import { MAX_NAME } from '../kinds/mcp/export.js';
import { inventoryForTools, mayHaveMcp } from '../server/mcp.js';
import {
  PROJECT_DEFAULT, PROJECT_RE, inventoryPath, projectsDir, sessionDir, startCommand, withProject,
} from './paths.js';
import { liveSession } from '../server/session.js';
import {
  isProjectFolder, liveSessions, projectFileNames, projectFolders, projectNames,
} from './projects.js';
import { fileStamp, sessionStamp } from '../server/session-tools.js';
import { callTool, directTools, listedTargets, toolDefinitions } from '../server/tools.js';

// One MCP server for every project: the names, and allProjects, what answers for every running project. A
// target is named PROJECT/TARGET, and the default project is default: neither a project name nor a target name may hold a
// slash, so such a name is read in one way only. A call runs with the short name of its target and the environment of
// its project, as a call of ksproxy mcp --project does, and the full name is put in on the way out.

// { project, target } of a name PROJECT/TARGET, project null for default. null for anything else: a value that is not a
// text, no slash or more than one, or a part that breaks its name rule. A name without a project is never guessed. At
// most three parts are made, however many slashes the text holds.
export function parseName(text) {
  if (typeof text !== 'string') return null;
  const [project, target, ...more] = text.split('/', 3);
  if (target === undefined || more.length > 0 || !PROJECT_RE.test(project) || !NAME_RE.test(target)) return null;
  return { project: project === PROJECT_DEFAULT ? null : project, target };
}

// The name that parseName reads: shop/web1, or default/web1 for the default project, null.
export function fullName(project, target) {
  return `${project ?? PROJECT_DEFAULT}/${target}`;
}

// The end of a shortened name: _ and this many hex characters of the hash.
const HASH_LENGTH = 8;

// The name of one tool of a proxied MCP server: the plain name PROJECT__TARGET__TOOL, or a shortened one of at most
// MAX_NAME characters. It is shortened when the plain name is longer than that, and always when the project's name holds
// __: project a__b with target c and project a with target b could otherwise give the same name. The shortened name is
// the start of the plain one with each run of _ as one _, then _ and a hash of project, target and tool. So it never
// holds __ and a plain name always does: the two are never equal, whatever name a server gives its tool. Two shortened
// names are equal only when their starts and their hashes are. The name depends on project, target and tool only, so a
// tool has the same name in every run, whatever else is running.
export function directName(project, target, tool) {
  const owner = project ?? PROJECT_DEFAULT;
  const plain = `${owner}__${target}__${tool}`;
  if (!owner.includes('__') && plain.length <= MAX_NAME) return plain;
  const hash = crypto.createHash('sha256').update(JSON.stringify([owner, target, tool])).digest('hex');
  const start = plain.replace(/_+/g, '_').slice(0, MAX_NAME - HASH_LENGTH - 1).replace(/_$/, '');
  return `${start}_${hash.slice(0, HASH_LENGTH)}`;
}

const INSTRUCTIONS = 'Run commands on the ssh servers, Kubernetes clusters, local folders and service targets (databases, queues and HTTP APIs) of every project the user has running. '
  + 'A target is named PROJECT/TARGET, for example "shop/web1". Call list_targets first. Every call is checked against a per-target allowlist and logged. '
  + 'If a project is not running, ask the user to run "ksproxy start --project NAME", or "ksproxy start --all-projects" for every project.';
const INVALID_TARGET = 'invalid target: this server names a target PROJECT/TARGET, for example "shop/web1". Call list_targets for the names.';
const INVALID_PROJECT = 'invalid arguments: project must be the name of a project, as list_targets gives it';
const NONE_RUNNING = 'No project is running. Ask the user to run `ksproxy start --all-projects` in their terminal, or `ksproxy start --project NAME` for one project.';
const TARGET_ARGUMENT = 'Target as PROJECT/TARGET, as list_targets names it';
const PROJECT_ARGUMENT = 'Show only this project, by the name list_targets gives it';

const failed = (text) => ({ text, isError: true });

// The answer for a project that is not running. It is the same for a project that does not exist, so it tells nothing
// about the projects that are not running.
function notRunningText(root, project) {
  const who = project === null ? 'the default project' : `project "${project}"`;
  return `${who} is not running. Ask the user to run \`${startCommand(withProject(root, project))}\` in their terminal.`;
}

// What the tool list needs of the projects that have an inventory file: each with its environment and its inventory, as
// inventoryForTools gives it, and problem, which is not null when the projects folder cannot be read.
function everyInventory(root) {
  const { names, problem } = projectNames(root);
  const projects = names.map((project) => {
    const env = withProject(root, project);
    return { project, env, inventory: inventoryForTools(env) };
  });
  return { projects, problem };
}

// The kinds of every project in one: those of ksproxy, then one for each name of an own kind, of each project's
// inventory, or of its session when the inventory cannot be read. There is one tool for a name: its text is the one of
// the projects when all are equal, else "PROJECT: text" for each.
function unionKinds({ projects }) {
  const found = new Map();
  for (const { project, env, inventory } of projects) {
    const kinds = inventory === null ? kindsOfSession(liveSession(sessionDir(env))) : kindsOf(inventory);
    for (const kind of kinds.filter((one) => one.base !== undefined)) {
      const same = found.get(kind.key) ?? [];
      found.set(kind.key, [...same, { project: project ?? PROJECT_DEFAULT, kind }]);
    }
  }
  const own = [...found.values()].map((all) => {
    const [{ kind }] = all;
    const texts = all.map((one) => one.kind.tool.definition.description);
    const description = new Set(texts).size === 1 ? texts[0] : all.map((one, i) => `${one.project}: ${texts[i]}`).join(' ');
    return { ...kind, tool: { ...kind.tool, definition: { ...kind.tool.definition, description } } };
  });
  return [...KINDS, ...own];
}

// The targets of every inventory in one, for toolDefinitions. null, which lists the tool of every kind, when one of them
// or the projects folder cannot be read.
function unionOf({ projects, problem }, kinds) {
  const inventories = projects.map(({ inventory }) => inventory);
  if (problem !== null || inventories.includes(null)) return null;
  return Object.fromEntries(kinds.map(({ key }) => [key, inventories.flatMap((inventory) => inventory[key] ?? [])]));
}

// The definition of a fixed tool as this server lists it: the target argument says PROJECT/TARGET, and list_targets takes
// a project. It is a copy, as the definitions are shared with the servers of one project in the same process.
function fixedDefinition(definition, kinds) {
  const copy = structuredClone(definition);
  const { properties } = copy.inputSchema;
  const kind = kindByTool(definition.name, kinds);
  if (kind === undefined) properties.project = { type: 'string', description: PROJECT_ARGUMENT };
  else properties[kind.tool.nameKey].description = TARGET_ARGUMENT;
  return copy;
}

// The fixed tools for what everyInventory gives, as this server lists them.
export function fixedTools(known) {
  const kinds = unionKinds(known);
  return toolDefinitions(unionOf(known, kinds), [], undefined, kinds).map((definition) => fixedDefinition(definition, kinds));
}

// The tools that the MCP servers of the running projects give the agent, the default project first, then by project name:
// a Map from the name of directName to { project, target, tool, definition }, the definition as the session has it.
// A session is read only for a project whose inventory may hold an mcp target, as with one project. When the projects
// folder cannot be read, every running project may. A name that comes twice is left out, so it calls neither tool.
function directByName(root, { projects, problem }) {
  const owners = problem === null
    ? projects.filter(({ project, inventory }) => mayHaveMcp(inventory) && isProjectFolder(root, project))
    : liveSessions(root);
  const found = owners.flatMap(({ project, env }) => directTools(env).map(({ target, tool, definition }) => [
    directName(project, target, tool), {
      project, target, tool, definition,
    },
  ]));
  const count = new Map();
  for (const [name] of found) count.set(name, (count.get(name) ?? 0) + 1);
  return new Map(found.filter(([name]) => count.get(name) === 1));
}

// The definition of one of them for the agent: its name here, and a description that starts with the full name of its
// target and the name the MCP server gives the tool, in place of the start that ksproxy start wrote.
function directDefinition(name, {
  project, target, tool, definition,
}) {
  const { description, inputSchema } = definition;
  const written = `[from the MCP server "${target}"]`;
  const rest = description.startsWith(written) ? description.slice(written.length) : ` ${description}`;
  return { name, description: `[from the MCP server "${fullName(project, target)}", tool "${tool}"]${rest}`, inputSchema };
}

// What a name of directName holds: a plain one holds __, a shortened one ends with _ and the hash.
const DIRECT_NAME = new RegExp(`__|_[0-9a-f]{${HASH_LENGTH}}$`);

// A target of one project as list_targets shows it here: its full name, and for an mcp target the names that its tools
// have in the tool list of this server, in place of TARGET__TOOL. A target name holds no _, so the tool is all that
// follows it.
function listedHere(project, target) {
  const shown = { ...target, name: fullName(project, target.name) };
  if (target.tools !== undefined) {
    shown.tools = target.tools.map((name) => directName(project, target.name, name.slice(target.name.length + 2)));
  }
  return shown;
}

// The answer of a call with the full name of its target at the start of a refusal. Only the exact start that callTool and
// ksproxy start write for this call is replaced. The output of a program never is: a line of its own comes before it.
function withFullName(answer, word, project, target) {
  const start = `REFUSED (${word} ${target}): `;
  if (!answer.text.startsWith(start)) return answer;
  return { ...answer, text: `REFUSED (${word} ${fullName(project, target)}): ${answer.text.slice(start.length)}` };
}

// What look gives, or the code of the error it throws: a file or a folder that cannot be looked at changes a stamp, and
// never hides what changes elsewhere.
function orCode(look) {
  try {
    return look();
  } catch (err) {
    return err.code;
  }
}

// A function that gives a text which changes whenever the tool list for every project may have changed: with
// inventory.json, the projects folder and each project file, and with the project folders, the files of their sessions
// and the processes that sessions name. It reads no inventory and starts no program. session.json of a project is read
// when its own part changed, for its pid.
function stampOfAll(root) {
  const sessions = new Map();
  const sessionOf = (project) => {
    if (!sessions.has(project)) sessions.set(project, sessionStamp());
    return sessions.get(project)(sessionDir(withProject(root, project)));
  };
  return () => {
    const folder = projectsDir(root);
    const { names, problem } = projectFileNames(root);
    const files = [inventoryPath(root), folder, ...names.map((name) => path.join(folder, `${name}.json`))];
    return JSON.stringify([
      names, problem, files.map((file) => orCode(() => fileStamp(file))),
      [null, ...projectFolders(root)].map((project) => [project, orCode(() => sessionOf(project))]),
    ]);
  };
}

// What answers for every running project, as oneProject of src/server/mcp.js does for one, with projectOfCall in the place of
// call: serveAll of src/server/mcp-all.js makes the call of the backend, in which a call waits for its turn before it runs. A
// project that env names chooses nothing. The inventories and the sessions are read again at each question, so a project
// that was made or started later is found.
export function allProjects(env) {
  const root = withProject(env, null);

  // The run of one call of one project: callTool with the environment of that project only, so the session, the sockets,
  // the rules, the reviewer and the log are its own, as they are when run is called. options are those of callTool. gone
  // is the answer while the project is not running. A project folder that is a link is never followed.
  const runOf = ({
    project, target, word, gone,
  }, tool, args) => async (options) => {
    if (!isProjectFolder(root, project)) return failed(gone);
    const view = { target: (short) => fullName(project, short), noSession: () => gone };
    const answer = await callTool(tool, args, withProject(root, project), { ...options, view });
    return withFullName(answer, word, project, target);
  };

  // The run of list_targets: every running project, or only the one given, null for the default. It never rejects. A
  // session that cannot be shown fails the whole answer, and ksproxy start never writes one.
  const listOf = (only) => async ({ stderr, origin } = {}) => {
    try {
      const running = liveSessions(root).filter(({ project }) => only === undefined || project === only);
      if (running.length === 0) return { text: only === undefined ? NONE_RUNNING : notRunningText(root, only), isError: false };
      const targets = await Promise.all(running.map(async ({ project, session, env: own }) => {
        const shown = await listedTargets(session, own, { stderr, origin });
        return shown.map((target) => listedHere(project, target));
      }));
      const projects = running.map(({ project, session }) => ({ name: project ?? PROJECT_DEFAULT, startedAt: session.startedAt }));
      return { text: JSON.stringify({ projects, targets: targets.flat() }, null, 2), isError: false };
    } catch (err) {
      return failed(`internal error: ${err.message}`);
    }
  };

  const listCall = ({ project }) => {
    if (project === undefined) return { list: listOf(undefined) };
    if (typeof project !== 'string' || !PROJECT_RE.test(project)) return { answer: failed(INVALID_PROJECT) };
    return { list: listOf(project === PROJECT_DEFAULT ? null : project) };
  };

  // A tool of an MCP server is looked up by its whole name in the list that tools gives, and the name is never split. It
  // runs under the name that its session has for it. When the session has no such tool any more, the answer says the name
  // that the agent used.
  const directCall = (name, args) => {
    const unknown = `unknown tool: ${name}`;
    const item = DIRECT_NAME.test(name) ? directByName(root, everyInventory(root)).get(name) : undefined;
    if (item === undefined) return { answer: failed(unknown) };
    const { project, target, definition } = item;
    const run = runOf({
      project, target, word: kindByKey('mcp').word, gone: unknown,
    }, definition.name, args);
    return {
      project,
      run: async (options) => {
        const answer = await run(options);
        return answer.text === `unknown tool: ${definition.name}` ? failed(unknown) : answer;
      },
    };
  };

  // Where a call goes, before it runs. args is the object of the call, if it has one. { answer } for a call that reaches
  // no project and no log: a name that is not PROJECT/TARGET, a wrong project argument, an unknown tool. { list } for
  // list_targets, its run. Else { project, run }: the one project of the call, null for the default, and run(options),
  // which gives the answer and reads the session of the project when it is called, not before.
  const projectOfCall = (name, args = {}) => {
    if (name === 'list_targets') return listCall(args);
    const kind = kindByTool(name);
    // The tool of an own kind, NAME_exec, needs no list: the session of the project of the target decides.
    const own = kind === undefined ? ownNameOfTool(name) : null;
    if (kind === undefined && own === null) return directCall(name, args);
    const nameKey = kind?.tool.nameKey ?? 'target';
    if (typeof args[nameKey] !== 'string') return { answer: failed(`invalid arguments: ${nameKey} must be a string`) };
    const parsed = parseName(args[nameKey]);
    if (parsed === null) return { answer: failed(INVALID_TARGET) };
    const { project, target } = parsed;
    return {
      project,
      run: runOf({
        project, target, word: kind?.word ?? own, gone: notRunningText(root, project),
      }, name, { ...args, [nameKey]: target }),
    };
  };

  return {
    instructions: () => INSTRUCTIONS,
    tools() {
      const known = everyInventory(root);
      return [
        ...fixedTools(known),
        ...[...directByName(root, known)].map(([name, item]) => directDefinition(name, item)),
      ];
    },
    // What listWatch compares before it asks for tools again.
    stamp: stampOfAll(root),
    projectOfCall,
  };
}
