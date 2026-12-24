import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';

// The top of the homepage: one box for each way to install, each with its own Copy button (class has-copy).
const header = /<header>[\s\S]*?<\/header>/.exec(fs.readFileSync(new URL('../site/index.html', import.meta.url), 'utf8'))[0];

test('the homepage has a box for the curl line and one for the npm line, each under its label', () => {
  const boxes = [...header.matchAll(/<p class="label">([^<]*)<\/p>\s*<div class="codeblock has-copy">\s*<pre tabindex="0"><code>([^<]*)<\/code><\/pre>/g)];
  assert.deepEqual(boxes.map((m) => [m[1], m[2]]), [
    ['One program:', 'curl -fsSL https://ksproxy.github.io/cli/install.sh | sh'],
    ['With npm:', 'npm install -g @ksproxy/cli'],
  ]);
  assert.match(header, /<p>macOS and Linux, x86_64 and arm64\. No Node\.js needed to run it\. <a href="https:\/\/github\.com\/ksproxy\/cli\/blob\/main\/docs\/INSTALL\.md">Install guide<\/a><\/p>/);
  assert.ok(!header.includes('no npm dependencies'));
});
