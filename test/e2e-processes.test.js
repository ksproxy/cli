import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isPage, isStartOfProject } from '../e2e/driver/lib.js';

// How the e2e driver knows the processes of ksproxy by their command lines, from npm and as a program file
// (scripts/e2e.sh with E2E_PROGRAM), which starts itself without a script.

test('the page process: the script under node, or the program file alone', () => {
  assert.ok(isPage('/usr/local/bin/node --disable-sigusr1 --permission /opt/ksproxy/src/web/main.js'));
  assert.ok(isPage('/usr/local/bin/ksproxy'));
  assert.ok(!isPage('/usr/local/bin/ksproxy mcp'));
  assert.ok(!isPage('/usr/local/bin/ksproxy /123 password:'));
  assert.ok(!isPage('node /opt/ksproxy/e2e/driver/main.js a'));
});

test('the start of the project creds, from npm or as a program file, and not the shell that runs it', () => {
  assert.ok(isStartOfProject('node /usr/local/bin/ksproxy start --project creds --all', 'creds'));
  assert.ok(isStartOfProject('node --disable-sigusr1 /opt/ksproxy/bin/ksproxy.js start --project creds', 'creds'));
  assert.ok(isStartOfProject('ksproxy start --project creds --all', 'creds'));
  assert.ok(isStartOfProject('/usr/local/bin/ksproxy start --project creds', 'creds'));
  assert.ok(!isStartOfProject('bash -c ksproxy start --project creds', 'creds'));
  assert.ok(!isStartOfProject('script --command ksproxy start --project creds /dev/null', 'creds'));
  assert.ok(!isStartOfProject('ksproxy start --project creds-check', 'creds'));
  assert.ok(!isStartOfProject('ksproxy doctor --project creds', 'creds'));
});
