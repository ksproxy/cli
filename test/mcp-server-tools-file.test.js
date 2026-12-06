import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createStandIn, toolList } from './fixtures/mcp-server.js';
import { tempDir } from './temp.js';

// The stand-in without its transport: what it sends is collected.
function standIn(options) {
  const sent = [];
  const io = {
    send: (message) => sent.push(message), raw() {}, endless: () => () => {}, record() {}, exit() {},
  };
  const stand = createStandIn({ era: 'legacy', ...options }, io);
  stand.receive({ jsonrpc: '2.0', id: 1, method: 'initialize' });
  stand.receive({ jsonrpc: '2.0', method: 'notifications/initialized' });
  let id = 1;
  return {
    list() {
      id += 1;
      stand.receive({ jsonrpc: '2.0', id, method: 'tools/list' });
      return sent.find((message) => message.id === id).result.tools.map((tool) => tool.name);
    },
  };
}

test('toolsFile: each tools/list reads the list from the file again', { timeout: 15000 }, () => {
  const file = path.join(tempDir('ksp-again-'), 'tools.json');
  fs.writeFileSync(file, JSON.stringify(toolList(2)));
  const stand = standIn({ toolsFile: file, tools: 5 });
  assert.deepEqual(stand.list(), ['tool_1', 'tool_2']);
  fs.writeFileSync(file, JSON.stringify([...toolList(1), { name: 'later', description: 'new', inputSchema: { type: 'object' } }]));
  assert.deepEqual(stand.list(), ['tool_1', 'later']);
  fs.writeFileSync(file, '[]');
  assert.deepEqual(stand.list(), []);
});

test('without toolsFile the list is the one of tools, as before', { timeout: 15000 }, () => {
  assert.deepEqual(standIn({ tools: 2 }).list(), ['tool_1', 'tool_2']);
});
