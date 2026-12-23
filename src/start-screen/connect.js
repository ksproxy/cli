// The lines of the page that the key c shows: what a browser, an agent on this machine and one on another machine need to
// connect to this start. The one place of the screen that shows the address of the web page. It shows no token: a second
// terminal serves the targets to other machines.

const LABEL_WIDTH = 16;
const labelled = (label, text) => ` ${label.padEnd(LABEL_WIDTH)}${text}`;

// The line that an owner pastes on another machine, for one project of the listener.
export const addCommand = ({ name, url }, token) => `claude mcp add --transport http ksproxy-${name} ${url} --header "Authorization: Bearer ${token}"`;

// web is the address of the page of --view, 'ended' once that page has ended by itself, or null without one; local the
// command for an agent on this machine.
export function connectLines({ web, local }) {
  return [
    labelled('Web page:', web ?? 'none (start with --view)'),
    labelled('This machine:', local),
    labelled('Other machines:', 'ksproxy expose --all --listen HOST:PORT   in a second terminal'),
  ];
}
