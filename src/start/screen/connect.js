// The lines of the box that the key a shows: what a browser, an agent on this machine and one on another machine need to
// connect to this start. The one place of the screen that shows the address of the web page. It shows no token: a second
// terminal serves the targets to other machines. Each value has a line of its own, so that it is copied alone.

// web is the address of the page of --view, 'ended' once that page has ended by itself, or null without one; local the
// command for an agent on this machine; serves the flags of expose for the projects of this start.
export function connectLines({ web, local, serves }) {
  return [
    'Web page:', `  ${web ?? 'none (start with --view)'}`,
    '',
    'This machine:', `  ${local}`,
    '',
    'Other machines:', `  ksproxy expose ${serves} --listen HOST:PORT`, '  in a second terminal',
  ];
}
