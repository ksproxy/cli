import test from 'node:test';
import assert from 'node:assert/strict';
import { connectLines } from '../src/start-screen/connect.js';

// The lines of the page of the key c: what a browser and an agent need to connect to this start.

const OTHERS = ' Other machines: ksproxy expose --all --listen HOST:PORT   in a second terminal';

test('connectLines: the web page, this machine, and the command that serves other machines', () => {
  assert.deepEqual(connectLines({ web: 'http://127.0.0.1:52144/#k=4fa9', local: 'ksproxy mcp-template claude' }), [
    ' Web page:       http://127.0.0.1:52144/#k=4fa9',
    ' This machine:   ksproxy mcp-template claude',
    OTHERS,
  ]);
});

test('connectLines: without --view the first line says so, and a page that has ended says ended', () => {
  const first = (web) => connectLines({ web, local: 'x' })[0];
  assert.equal(first(null), ' Web page:       none (start with --view)');
  assert.equal(first('ended'), ' Web page:       ended');
});
