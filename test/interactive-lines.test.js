import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { withProject } from '../src/paths.js';
import { cleanupAll, makeWorld } from './start-helpers.js';
import {
  GO_BACK, choose, closeScreens, goBack, onNormal, openScreen, pickAll, showing, shown, type, writeProject,
} from './interactive-run.js';

// What a start writes while it runs inside ksproxy --interactive: log lines, never the table of ksproxy start, on the
// normal screen while it opens, and nothing on the full screen. The Log screen gets every line.

after(async () => {
  await closeScreens();
  cleanupAll();
});

const LIMIT = { timeout: 120000 };
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const OUTPUT = `a made-up line of the server ${'x'.repeat(100)}`;
const server = (name, options) => ({
  name, description: `the ${name} server`, command: [process.execPath, STAND_IN, JSON.stringify(options)], allow: ['tool_1'],
});

// A screen with the project shop, started: every target chosen, ready, still on the normal screen.
async function startedShop(targets, host = {}) {
  const world = await makeWorld();
  writeProject(world.env, 'shop', { mcp: targets });
  const t = openScreen(world.env, { size: { columns: 100, rows: 30 }, host });
  await choose(t, 'shop');
  type(t, 's');
  await pickAll(t);
  await onNormal(t, '[shop] Leave this running', 30000);
  await onNormal(t, GO_BACK, 30000);
  return { t, env: withProject(world.env, 'shop') };
}

async function quit(t) {
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await t.done, 0);
}

test('a start in the screen writes log lines and no table, and the Log screen gets each line of it', LIMIT, async () => {
  const { t } = await startedShop([server('live', { tools: 2 }), server('ended', { stderrText: `${OUTPUT}\n`, exitAt: 1 })]);
  const text = t.grid.normalText();
  // Nothing of the table: no header, no row with the status before the name, no summary.
  assert.doesNotMatch(text, /KIND +STATUS/);
  assert.doesNotMatch(text, /mcp +(UP|SKIPPED) +(live|ended)/);
  assert.doesNotMatch(text, /\d targets?: /);
  // The lines of a log, each with its time.
  assert.match(text, /\d\d:\d\d:\d\d +mcp +shop\/live +UP +the live server, 1 of 2 tools/);
  assert.match(text, /\d\d:\d\d:\d\d +mcp +shop\/ended +SKIPPED/);
  // The command that adds ksproxy to an agent, for this project.
  assert.match(text, /\[shop\] Connect your agent \(once\): ksproxy mcp-template claude --project shop/);
  await goBack(t);
  await choose(t, 'shop');
  type(t, 'l');
  await showing(t, '* ');
  const rows = shown(t).split('\n');
  for (const part of [/ mcp +live +UP +the live server, 1 of 2 tools/, / mcp +ended +SKIPPED /, /^\* .*mcp +ended +the MCP server failed: /,
    /^\* .*mcp +ended +stderr: a made-up line of the server x+/, / READY/]) {
    assert.ok(rows.some((row) => part.test(row)), `${part}\n${shown(t)}`);
  }
  await quit(t);
});
