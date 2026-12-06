#!/usr/bin/env node
// A child process for test/kind-again.test.js: it holds a probe and a call of the test kind and never releases them. With
// a short waitMs the process must end by itself; a hold that waits again and again keeps it alive for ever.
import { againControl, againKind } from './kind-again.js';

const kind = againKind('agn');
againControl.waitMs = 200;
againControl.holdProbes = true;
againControl.holdCalls = true;
const opened = { again: { nonce: 'n1' } };
const [probe, call] = await Promise.all([
  kind.probe({ name: 'a1' }, { opened }),
  kind.perform({ name: 'a1' }, {}, { opened, secrets: {}, signal: new AbortController().signal }),
]);
process.stdout.write(`${probe} ${call.exitCode}\n`);
