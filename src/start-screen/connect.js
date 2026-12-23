// The lines of the page that the key c shows: what a browser, an agent on this machine and one on another machine need to
// connect to this start. The one place of the screen that shows the address of the web page and the token of the listener,
// the token only when this start made it: no file keeps its text.

const LABEL_WIDTH = 16;
const labelled = (label, texts) => texts.map((text, i) => ` ${(i === 0 ? label : '').padEnd(LABEL_WIDTH)}${text}`);
const dayOf = (iso) => iso.slice(0, 10);

// The line that an owner pastes on another machine, for one project of the listener.
export const addCommand = ({ name, url }, token) => `claude mcp add --transport http ksproxy-${name} ${url} --header "Authorization: Bearer ${token}"`;

function tokenText({ state, record }) {
  if (state === 'ok') return `from ${dayOf(record.created)}, expires ${dayOf(record.expires)}; only the start that made it can show it`;
  if (state === 'expired') return `expired ${dayOf(record.expires)}`;
  return state === 'unreadable' ? 'the token file cannot be read' : state;
}

function listenerLines({ servers, token }) {
  const now = token();
  if (now.text !== null) return labelled('Other machines:', servers.map((server) => addCommand(server, now.text)));
  return [
    ...labelled('Other machines:', servers.map(({ name, url }) => (servers.length === 1 ? url : `${name}: ${url}`))),
    ...labelled('Token:', [tokenText(now)]),
  ];
}

// web is the address of the page of --view, or null; local the command for an agent on this machine; listener null, or
// { servers: [{ name, url }], token() }, whose token gives { text, state, record }: text null when it is not known here.
export function connectLines({ web, local, listener }) {
  return [
    ...labelled('Web page:', [web ?? 'none (start with --view)']),
    ...labelled('This machine:', [local]),
    ...(listener === null ? labelled('Other machines:', ['none (start with --listen)']) : listenerLines(listener)),
  ];
}
