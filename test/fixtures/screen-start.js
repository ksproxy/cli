#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { start } from '../../src/start/start.js';
import { DEFAULT_FORMAT } from '../../src/log/log-format.js';

// A stand-in for the screen of start --interactive, for the tests of the process group of a cluster proxy: one
// process that runs start inside itself, with a stand-in process for that start and a stand-in host.screen,
// whose presence makes the kinds run as in the screen. It asks for log lines (logFormat), not the table, which a
// process without a terminal writes at its end. The test starts it
// in a process group of its own, as a terminal starts a job. A SIGINT to that group, a Ctrl-C at the terminal, is the
// screen's own: it writes sigint and goes to no start. The lines on stdout: proxy PID once the cluster lab is UP, the pid
// of its proxy; ready once the session is ready; sigint; exit N when start has ended. The line stop on stdin stops the
// start, as the screen's stop does. With the argument fail-at-up the start fails with a made-up error as soon as its
// cluster is UP, before the session is ready. The lines of the start go to stderr.
const failAtUp = process.argv[2] === 'fail-at-up';
const tell = (line) => process.stdout.write(`${line}\n`);

function stream(onText) {
  const s = new EventEmitter();
  s.isTTY = false;
  s.write = (text) => {
    process.stderr.write(text);
    onText(text);
    return true;
  };
  return s;
}

const proc = new EventEmitter();
let ready = false;
proc.stdout = stream((text) => {
  if (!ready && text.includes('Leave this running')) {
    ready = true;
    tell('ready');
  }
});
proc.stderr = stream((text) => {
  if (!/kube +lab +UP/.test(text)) return;
  const record = JSON.parse(fs.readFileSync(path.join(process.env.KSPROXY_STATE_DIR, 's', 'kube-lab.pid'), 'utf8'));
  tell(`proxy ${record.pid}`);
  if (failAtUp) proc.emit('uncaughtException', new Error('a made-up failure'));
});
proc.stdin = { isTTY: false };
proc.pid = process.pid;
proc.execPath = process.execPath;

process.on('SIGINT', () => tell('sigint'));
process.stdin.setEncoding('utf8');
process.stdin.on('data', (text) => {
  if (text.includes('stop')) proc.emit('SIGINT');
});

const code = await start({ all: true, logFormat: DEFAULT_FORMAT }, process.env, {
  process: proc, screen: { targets() {}, register() {}, connect() {}, close() {}, open() {} },
});
tell(`exit ${code}`);
process.exit(0);
