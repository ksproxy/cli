import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { tempDir } from './temp.js';
import { activityText } from '../src/kinds/mcp/activity.js';
import { answerOf } from '../src/kinds/mcp/answer.js';
import { listenForAnswer, newState } from '../src/kinds/mcp/browser-login.js';
import { discover } from '../src/kinds/mcp/discover.js';
import mcp from '../src/kinds/mcp/index.js';
import { openMaster } from '../src/kinds/ssh/master.js';

// The words of the database, queue, MCP and ssh kinds that no other test holds as a whole text.

test('one second is said as one second', () => {
  const failed = answerOf({ httpError: { status: 429, retryAfter: 1 } }, { maxBytes: 100, seconds: 1, hidden: [] });
  assert.equal(failed.stderr, 'the MCP server answered HTTP 429, retry after 1 second');
  const line = activityText({ step: 'ping', status: null, ms: 5, outcome: { kind: 'timeout', limitMs: 1000 } }, []);
  assert.match(line, / {2}timed out after 1 second$/);
  const notes = mcp.agentSection({ name: 'jira', allow: [], tools: [], arguments: {}, timeoutSeconds: 1 });
  assert.ok(notes.endsWith(' A call stops after 1 second.'), notes);
});

const get = (address) => new Promise((resolve, reject) => {
  http.get(address, { agent: false }, (res) => {
    let body = '';
    res.on('data', (chunk) => { body += chunk; });
    res.on('end', () => resolve(body));
  }).on('error', reject);
});

test('the pages of the browser login, and a port that cannot be used', { timeout: 20000 }, async () => {
  const listener = await listenForAnswer({ port: 0 });
  const port = Number(new URL(listener.redirectUri).port);
  try {
    assert.deepEqual(await listenForAnswer({ port }), { error: `could not use the port ${port} for the answer of the browser` });
    for (const [query, page] of [
      ['code=c', "ksproxy: the browser's part of the login is done; you can close this tab"],
      ['error=denied', 'ksproxy: the login failed; see the terminal'],
    ]) {
      const state = newState();
      const wait = listener.wait({ state, issuer: 'https://issuer.example.com', issRequired: false });
      assert.equal(await get(`${listener.redirectUri}?state=wrong`), 'ksproxy: this is not the answer this login waits for');
      assert.equal(await get(`${listener.redirectUri}?state=${state}&${query}`), page);
      await wait;
    }
  } finally {
    await listener.close();
  }
});

test('a login whose authorization server has no metadata says that it could not be read', async () => {
  const url = 'https://mcp.example.com/mcp';
  const resource = { resource: url, authorization_servers: ['https://login.example.com'] };
  const fetchImpl = async (address) => {
    if (String(address).includes('oauth-protected-resource')) return new Response(JSON.stringify(resource), { status: 200 });
    return new Response('', { status: 404 });
  };
  assert.deepEqual(await discover(url, { fetchImpl }), { error: 'could not read the metadata of the authorization server' });
});

test('an identity file that is a folder is named in quotes', async () => {
  const folder = fs.realpathSync(tempDir('ks-idf-'));
  const got = await openMaster({ socket: path.join(folder, 's'), host: 'web1', identityFile: folder }, { ...process.env });
  assert.deepEqual(got, { ok: false, error: `identity file is not a regular file: "${folder}"` });
});
