import test from 'node:test';
import assert from 'node:assert/strict';
import { connectLines } from '../src/start-screen/connect.js';

// The lines of the page of the key c: what a browser and an agent need to connect to this start.

const RECORD = { created: '2026-12-20T08:00:00.000Z', expires: '2027-12-20T08:00:00.000Z' };
const ONE = [{ name: 'default', url: 'http://192.0.2.20:7443/mcp' }];
const TWO = [
  { name: 'default', url: 'http://192.0.2.20:7443/mcp' },
  { name: 'shop', url: 'http://192.0.2.20:7443/p/shop/mcp' },
];
const listener = (servers, token) => ({ servers, token: () => ({ text: null, state: 'ok', record: RECORD, ...token }) });

test('connectLines: the web page, this machine, and the line for other machines with a token made in this start', () => {
  assert.deepEqual(connectLines({
    web: 'http://127.0.0.1:52144/#k=4fa9',
    local: 'ksproxy mcp-template claude',
    listener: listener(ONE, { text: 'ksp_abc' }),
  }), [
    ' Web page:       http://127.0.0.1:52144/#k=4fa9',
    ' This machine:   ksproxy mcp-template claude',
    ' Other machines: claude mcp add --transport http ksproxy-default http://192.0.2.20:7443/mcp --header "Authorization: Bearer ksp_abc"',
  ]);
});

test('connectLines: several projects have a line each, under one label', () => {
  const lines = connectLines({ web: null, local: 'ksproxy mcp-template claude --all-projects', listener: listener(TWO, { text: 'ksp_abc' }) });
  assert.deepEqual(lines.slice(2), [
    ' Other machines: claude mcp add --transport http ksproxy-default http://192.0.2.20:7443/mcp --header "Authorization: Bearer ksp_abc"',
    '                 claude mcp add --transport http ksproxy-shop http://192.0.2.20:7443/p/shop/mcp --header "Authorization: Bearer ksp_abc"',
  ]);
});

test('connectLines: a token of an earlier start shows its dates and the addresses, never a text', () => {
  assert.deepEqual(connectLines({ web: null, local: 'x', listener: listener(ONE) }).slice(2), [
    ' Other machines: http://192.0.2.20:7443/mcp',
    ' Token:          from 2026-12-20, expires 2027-12-20; only the start that made it can show it',
  ]);
  assert.deepEqual(connectLines({ web: null, local: 'x', listener: listener(TWO) }).slice(2), [
    ' Other machines: default: http://192.0.2.20:7443/mcp',
    '                 shop: http://192.0.2.20:7443/p/shop/mcp',
    ' Token:          from 2026-12-20, expires 2027-12-20; only the start that made it can show it',
  ]);
});

test('connectLines: a token that lets nobody in says why', () => {
  const said = (token) => connectLines({ web: null, local: 'x', listener: listener(ONE, token) }).at(-1);
  assert.equal(said({ state: 'revoked' }), ' Token:          revoked');
  assert.equal(said({ state: 'expired' }), ' Token:          expired 2027-12-20');
  assert.equal(said({ state: 'none', record: null }), ' Token:          none');
  assert.equal(said({ state: 'unreadable', record: null }), ' Token:          the token file cannot be read');
});

test('connectLines: what this start does not have names the option that gives it', () => {
  assert.deepEqual(connectLines({ web: null, local: 'ksproxy mcp-template claude', listener: null }), [
    ' Web page:       none (start with --view)',
    ' This machine:   ksproxy mcp-template claude',
    ' Other machines: none (start with --listen)',
  ]);
});
