#!/usr/bin/env node
// A child process for test/control.test.js: it runs the control server with a long requestTimeoutMs, ends a connection in
// the way the scenario says, lets the handle settle LATER, closes the server, and then does nothing. The process must end
// by itself: a timer of the server that is left keeps it alive for the whole requestTimeoutMs.
//   node control-child.js SOCKET SCENARIO   with SCENARIO close (the server closes first) or leave (the client leaves first)
import net from 'node:net';
import { askControl, startControlServer } from '../../src/server/control.js';

const [socket, scenario] = process.argv.slice(2);
const until = async (ready) => {
  while (!ready()) await new Promise((resolve) => { setTimeout(resolve, 10); });
};

let release;
const gate = new Promise((resolve) => { release = resolve; });
let reached = false;
let sentAfterGate = null;
const control = await startControlServer({
  socket,
  requestTimeoutMs: 60000,
  handle: async (name, send) => {
    reached = true;
    await gate;
    sentAfterGate = send({ line: 'late' });
  },
});

if (scenario === 'close') {
  const asked = askControl(socket, 'web1', () => {});
  await until(() => reached);
  await control.close();
  // The connection has seen its close by the time the handle settles: a timer started then would never be cleared.
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  release();
  await asked;
} else {
  const conn = net.connect(socket);
  conn.on('error', () => {});
  conn.on('connect', () => conn.write('{"reconnect":"web1"}\n'));
  await until(() => reached);
  conn.destroy();
  await new Promise((resolve) => { conn.on('close', resolve); });
  // The server sees the close a little later: a write on a destroyed connection says false.
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  release();
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  await control.close();
}
process.stdout.write(`${sentAfterGate}\n`);
