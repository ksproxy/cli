// The lines of the page that the key c shows: what a browser, an agent on this machine and one on another machine need to
// connect to this start. The one place of the screen that shows the address of the web page. It shows no token: a second
// terminal serves the targets to other machines.

const LABEL_WIDTH = 16;
const labelled = (label, text) => ` ${label.padEnd(LABEL_WIDTH)}${text}`;

// web is the address of the page of --view, 'ended' once that page has ended by itself, or null without one; local the
// command for an agent on this machine; serves the flags of expose for the projects of this start.
export function connectLines({ web, local, serves }) {
  return [
    labelled('Web page:', web ?? 'none (start with --view)'),
    labelled('This machine:', local),
    labelled('Other machines:', `ksproxy expose ${serves} --listen HOST:PORT   in a second terminal`),
  ];
}
