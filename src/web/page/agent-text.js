// The text that the Agents screen gives to copy: the command or the JSON that connects an agent. It is built here, in the
// browser, from the names of the projects and the addresses of the listener, and mirrors claudeCommand and mcpConfig of
// src/cli/agent-md.js and the command of src/server/listener-lines.js (a test compares them for many inputs, so that they never differ).
// The page never has the token: the text holds the word TOKEN.

export const TOKEN = 'TOKEN';
// The flags that go after node, as in NODE_FLAGS of src/cli/agent-md.js.
const NODE_FLAGS = ['--disable-sigusr1'];
const SAFE_WORD = /^[A-Za-z0-9_\-./:@%+=,]+$/;

// A word for the shell: as it is when it has only safe signs, else in single quotes.
export const shellWord = (word) => (SAFE_WORD.test(word) ? word : `'${word.replaceAll("'", "'\\''")}'`);

// The words that start the server. Without full paths the program is ksproxy; with { nodePath, binPath } they are the
// words of claudeCommand. project is a name or null; everyProject says every project that runs.
export function serverWords({
  project = null, everyProject = false, full = null,
} = {}) {
  const one = project === null ? [] : ['--project', project];
  const rest = ['mcp', ...(everyProject ? ['--all-projects'] : one)];
  if (full === null) return ['ksproxy', ...rest];
  // A program file has no script: nodePath is that file.
  return full.binPath === null ? [full.nodePath, ...rest] : [full.nodePath, ...NODE_FLAGS, full.binPath, ...rest];
}

// The command that adds the server to Claude Code, as claudeCommand does.
export function claudeText(options = {}) {
  const words = serverWords(options).map(shellWord).join(' ');
  return `claude mcp add ${options.everyProject === true ? '-s user ' : ''}ksproxy -- ${words}`;
}

// The JSON of the server, as mcpConfig does, printed as ksproxy mcp-template json prints it.
export function jsonText(options = {}) {
  const [command, ...args] = serverWords(options);
  return JSON.stringify({ mcpServers: { ksproxy: { command, args } } }, null, 2);
}

// The address of the MCP server of a project on the listener, as projectUrl of src/server/listener-lines.js: /mcp for the default
// project, /p/NAME/mcp for another, on the first address that has no zone.
export function projectUrl(tls, addresses, project) {
  const address = addresses.find((text) => !text.includes('%')) ?? addresses[0].replace('%', '%25');
  return `${tls ? 'https' : 'http'}://${address}${project === 'default' ? '/mcp' : `/p/${project}/mcp`}`;
}

// The text for an agent on another machine: one server for each project, which holds its own url. program is claude or json.
export function remoteText(program, tls, addresses, projects) {
  return projects.map((project) => {
    const name = `ksproxy-${project}`;
    const url = projectUrl(tls, addresses, project);
    if (program === 'claude') return `claude mcp add --transport http ${name} ${url} --header "Authorization: Bearer ${TOKEN}"`;
    return JSON.stringify({ mcpServers: { [name]: { url, headers: { Authorization: `Bearer ${TOKEN}` } } } }, null, 2);
  }).join('\n\n');
}

// The text of a choice of the Agents screen: program claude or json, machine here or other, projects the list of the
// names that the text is for (every is true for all of them). The listener is its line of the stream.
export function agentText({
  program, machine, projects, every, listener, full = null,
}) {
  if (machine === 'other') {
    return listener.on ? remoteText(program, listener.tls, listener.addresses, projects) : '';
  }
  const options = every ? { everyProject: true, full } : { project: projects[0] === 'default' ? null : projects[0], full };
  return program === 'claude' ? claudeText(options) : jsonText(options);
}
