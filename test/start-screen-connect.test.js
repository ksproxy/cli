import test from 'node:test';
import assert from 'node:assert/strict';
import { connectLines } from '../src/start/screen/connect.js';

// The lines of the box of the key a: what a browser and an agent need to connect to this start.

test('connectLines: the web page, this machine, and the command that serves other machines, each value on a line of its own', () => {
  assert.deepEqual(connectLines({ web: 'http://127.0.0.1:52144/#k=4fa9', local: 'ksproxy mcp-template claude', serves: '--all' }), [
    'Web page:',
    '  http://127.0.0.1:52144/#k=4fa9',
    '',
    'This machine:',
    '  ksproxy mcp-template claude',
    '',
    'Other machines:',
    '  ksproxy expose --all --listen HOST:PORT',
    '  in a second terminal',
  ]);
});

test('connectLines: without --view the web page says so, and a page that has ended says stopped', () => {
  const web = (value) => connectLines({ web: value, local: 'x', serves: '--all' })[1];
  assert.equal(web(null), '  none; start with --view');
  assert.equal(web('ended'), '  stopped');
});

test('connectLines: the command for other machines has the flags of the projects of this start', () => {
  const others = (serves) => connectLines({ web: null, local: 'x', serves })[7];
  assert.equal(others('--all-projects --all'), '  ksproxy expose --all-projects --all --listen HOST:PORT');
  assert.equal(others('--project shop --all'), '  ksproxy expose --project shop --all --listen HOST:PORT');
});
