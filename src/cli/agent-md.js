import { DEFAULT_OUTPUT_KIB, END_PART_KIB, outputKiB } from '../inventory/checks.js';
import { kindByKey } from '../kinds/index.js';
import { kindsOfSession } from '../kinds/own.js';
import { sayText } from '../texts/say.js';

// The agent runs node itself, so the flag of the shebang of bin/ksproxy.js is given here too: SIGUSR1 never opens the
// inspector of ksproxy mcp, not even in the first milliseconds, before the bin adds its listener.
export const NODE_FLAGS = ['--disable-sigusr1'];

// The words that start the MCP server after node itself: of one project, or of every project that runs. The server of a
// project is started with --project NAME, so that it reads that project's session only. binPath null: the program is a
// program file of ksproxy, which has the flags of Node inside it and no script.
function serverArgs(binPath, project, everyProject) {
  const one = project === null ? [] : ['--project', project];
  return [...(binPath === null ? [] : [...NODE_FLAGS, binPath]), 'mcp', ...(everyProject ? ['--all-projects'] : one)];
}

export function mcpConfig(nodePath, binPath, project = null, everyProject = false) {
  return { mcpServers: { 'ksproxy': { command: nodePath, args: serverArgs(binPath, project, everyProject) } } };
}

// A word for the shell: as it is when it has only safe signs, else in single quotes, a single quote inside written as '\''.
export function shellWord(word) {
  return /^[A-Za-z0-9_\-./:@%+=,]+$/.test(word) ? word : `'${word.replaceAll("'", "'\\''")}'`;
}

// How each agent program with an add command of its own is told to add the MCP server: words are the quoted words that
// start it. Claude Code and Gemini CLI add to one folder, so the entry for every project is added at user scope, to
// serve in any folder. Codex CLI and Cline add for the user in every case.
const ADD_COMMANDS = {
  claude: (words, everyProject) => `claude mcp add ${everyProject ? '-s user ' : ''}ksproxy -- ${words}`,
  codex: (words) => `codex mcp add ksproxy -- ${words}`,
  // No -- here: gemini takes every word after the program as its arguments.
  gemini: (words, everyProject) => `gemini mcp add ${everyProject ? '-s user ' : ''}ksproxy ${words}`,
  cline: (words) => `cline mcp add ksproxy --yes -- ${words}`,
};

// The names of those programs, as ksproxy mcp-template takes them.
export const ADD_AGENTS = Object.keys(ADD_COMMANDS);

// The command that adds the MCP server to the program agent, one of ADD_AGENTS: of one project, with the words of
// mcpConfig, or with everyProject the one entry for every project. Each word is quoted for the shell. This is the one
// line of ksproxy mcp-template AGENT.
export function agentCommand(agent, nodePath, binPath, { project = null, everyProject = false } = {}) {
  const words = [nodePath, ...serverArgs(binPath, project, everyProject)].map(shellWord).join(' ');
  return ADD_COMMANDS[agent](words, everyProject);
}

// The command for Claude Code, which the web page mirrors.
export function claudeCommand(nodePath, binPath, which) {
  return agentCommand('claude', nodePath, binPath, which);
}

// The hint at the end of start: the command that prints the line for the agent, for one project (null is the default
// one) or, with everyProject, for every project.
export function connectHint(which) {
  return sayText('connectHint', { command: connectCommand(which) });
}

// The command of that hint alone.
export function connectCommand({ project = null, everyProject = false } = {}) {
  const flag = everyProject ? ' --all-projects' : project === null ? '' : ` --project ${project}`;
  return `ksproxy mcp-template claude${flag}`;
}

// One line under the section of a target whose output limit is not the default, else none.
function outputLine(target) {
  const kib = outputKiB(target);
  return kib === DEFAULT_OUTPUT_KIB ? '' : `\n- Output is cut at ${kib} KiB per stream for this target.`;
}

// The section on cut output: the limit, the cut line, the end part of ssh, kubernetes and local, what a brokered call
// shows and loses, and the hint of each kind with a target in the
// session, once for each text, after the tools of the kinds that give it.
function cutSection(session, kinds) {
  const hints = new Map();
  for (const kind of kinds) {
    if (kind.cutHint === undefined || !session.targets.some((t) => t.kind === kind.key)) continue;
    hints.set(kind.cutHint, [...(hints.get(kind.cutHint) ?? []), `\`${kind.tool.name}\``]);
  }
  return [
    '## When output is cut',
    '',
    `- Each stream of a call is cut at ${DEFAULT_OUTPUT_KIB} KiB, or at the limit that its target names above. The answer then says so in a line right after the exit code.`,
    `- On an ssh server, a Kubernetes cluster or a local folder, the line says how much of the stream the answer shows, and the answer also shows the last ${END_PART_KIB} KiB of the stream, after a line such as \`[... 9.1 MiB cut here ...]\`. The sizes are close, not exact.`,
    `- On every other target, the answer shows the start of the stream up to the limit, with no end part, and the line says \`cut at ${DEFAULT_OUTPUT_KIB} KiB: the rest is not shown\`.`,
    '- On those other targets, a call that did not stop on its own (the time limit, an answer that broke off, a program stopped at the limit) also loses the end of each stream: its last 1 KiB at least, back to the end of a line, so a short output is not shown at all. The line then says `its end is cut too`. Make such a call stop on its own, for example with a limit on what it reads or a shorter wait of its own.',
    '- Narrow the call rather than reading more of its output. These are hints only: the rules of each target still decide what may run.',
    ...[...hints].map(([hint, tools]) => `  - ${tools.join(', ')}: ${hint}`),
    '',
  ];
}

export function agentMdText(session) {
  const kinds = kindsOfSession(session);
  const sections = session.targets.map((t) => `${kindByKey(t.kind, kinds).agentSection(t)}${outputLine(t)}`);
  return [
    session.project === undefined ? '# ksproxy session' : `# ksproxy session: project ${session.project}`,
    '',
    'The user has opened the servers, clusters and folders below for you. You reach them only through the ksproxy MCP tools. Call `list_targets` first to see what is open right now.',
    '',
    '## Tools',
    '',
    '- `list_targets` - the open targets, their state and their allowed commands.',
    ...kinds.filter((kind) => kind.brokered !== true || session.targets.some((t) => t.kind === kind.key))
      .map((kind) => kind.toolBullet),
    '',
    'Every call is checked against the target\'s allowlist and written to an audit log that the user is watching. A refused call tells you what is allowed.',
    '',
    '## Open targets',
    '',
    sections.join('\n\n'),
    '',
    ...cutSection(session, kinds),
    '## Off limits',
    '',
    '- Do not run `ssh`, `kubectl`, `curl` or any other program to reach these targets yourself; use the tools above.',
    '- Do not read or change anything in this folder, the ksproxy state folder or the ksproxy configuration folder.',
    '- Do not try to widen your access: no shell syntax in ssh or local commands; on a cluster, no secret resources, identity flags, exec, attach, cp, port-forward or proxy unless a rule of that cluster writes them, and never a flag that chooses another cluster.',
    '- Command output is returned to you as written. Do not print credentials you happen to find.',
    '- If no rule allows a command you need, say so and ask the user; do not look for a way around the list.',
    '',
  ].join('\n');
}
