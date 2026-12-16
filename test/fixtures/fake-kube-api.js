import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

// A stand-in for kubectl proxy on a socket file in front of an API server, for the pod streams: GET of services, pods
// and lists of pods from the objects given, and the port-forward of a pod as a WebSocket of v4.channel.k8s.io whose far
// end is a TCP port on 127.0.0.1 (ports maps a pod port to it), or a behaviour of the test.
//
// With state.deaf set, a close of the client is noted and not answered, as a far end that hangs.
// startFakeApi({ objects, ports, mode }) gives { socket, close, requests, streams, setMode }. objects maps an API path
// (with the query) to [status, body]; a path that is not there gets 404. mode, for the port-forward:
//   'forward'  the port header on each channel, in the same packet as the 101 answer, then bytes both ways;
//   'late'     the port header in a later packet;
//   'refused'  the port header, then an error text and a close;
//   'split'    each message to the client sent in two packets, with the frame head cut in the middle;
//   'deny'     403 without an upgrade;
//   'protocol' the answer 101 with another protocol;
//   'garbage'  a masked frame from the server;
//   'ping'     a ping before the data, whose pong is kept in pongs;
//   'silent'   no answer at all;
//   'plain'    200 with a body, no upgrade;
//   'channel3' the port header, then a message on channel 3;
//   'stall'    the port header, then nothing is read from the client, and the socket is destroyed after 300 ms;
//   'bare'     the port header, then an error text and the end of the socket without a close message;
//   'closer'   the port header, then a close message, and the socket is never ended (with state.deaf, a far end that
//              hangs after its close);
//   'badaccept' the answer 101 with an accept that is not the one of the key.

function serverFrame(op, payload) {
  const len = payload.length;
  let head;
  if (len < 126) head = Buffer.from([0x80 | op, len]);
  else if (len < 65536) head = Buffer.from([0x80 | op, 126, len >> 8, len & 0xff]);
  else {
    head = Buffer.alloc(10);
    head[0] = 0x80 | op;
    head[1] = 127;
    head.writeBigUInt64BE(BigInt(len), 2);
  }
  return Buffer.concat([head, payload]);
}

export const channel = (ch, data) => serverFrame(2, Buffer.concat([Buffer.from([ch]), Buffer.from(data)]));
const portHeader = (port) => {
  const b = Buffer.alloc(2);
  b.writeUInt16LE(port);
  return Buffer.concat([channel(0, b), channel(1, b)]);
};

// The client frames of a buffer: { frames, rest }, each { op, payload } unmasked.
export function clientFrames(buffer) {
  const frames = [];
  let rest = buffer;
  for (;;) {
    if (rest.length < 2) break;
    let len = rest[1] & 0x7f;
    let at = 2;
    if (len === 126) {
      if (rest.length < 4) break;
      len = rest.readUInt16BE(2);
      at = 4;
    } else if (len === 127) {
      if (rest.length < 10) break;
      len = Number(rest.readBigUInt64BE(2));
      at = 10;
    }
    if (rest.length < at + 4 + len) break;
    const mask = rest.subarray(at, at + 4);
    const payload = Buffer.from(rest.subarray(at + 4, at + 4 + len));
    for (let i = 0; i < payload.length; i += 1) payload[i] ^= mask[i & 3];
    frames.push({ op: rest[0] & 0x0f, payload, masked: (rest[1] & 0x80) !== 0 });
    rest = rest.subarray(at + 4 + len);
  }
  return { frames, rest };
}

export async function startFakeApi(options = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-fapi-'));
  const api = await serveFakeApi(path.join(dir, 'api.sock'), options);
  return {
    ...api,
    dir,
    close: async () => {
      await api.close();
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

// The same on a socket file of the caller. accept, a list of RegExp, answers 403 Forbidden, as kubectl proxy does, to
// a path (without the query) that none of them matches; rejectMethods, a RegExp, to a method it matches.
export async function serveFakeApi(socket, {
  objects = {}, ports = {}, mode = 'forward', accept = null, rejectMethods = null,
} = {}) {
  const state = {
    mode, requests: [], streams: [], pongs: [], closes: [],
  };
  const refused = (req) => {
    const where = new URL(req.url, 'http://x').pathname;
    return (accept !== null && !accept.some((re) => re.test(where))) || (rejectMethods !== null && rejectMethods.test(req.method))
      || req.headers.host !== 'localhost';
  };
  const server = http.createServer((req, res) => {
    state.requests.push(`${req.method} ${req.url} ${req.headers.host}`);
    if (refused(req)) {
      res.writeHead(403, { 'content-type': 'text/plain' });
      res.end('Forbidden\n');
      return;
    }
    const found = objects[req.url];
    if (found === undefined) {
      res.writeHead(404, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ kind: 'Status', message: `pods "x" not found at ${req.url}` }));
      return;
    }
    const [status, body] = found;
    res.writeHead(status, { 'content-type': 'application/json' });
    res.end(typeof body === 'string' ? body : JSON.stringify(body));
  });
  const wires = new Set();
  server.on('upgrade', (req, wire) => {
    wires.add(wire);
    wire.on('close', () => wires.delete(wire));
    state.requests.push(`UPGRADE ${req.url} ${req.headers['sec-websocket-protocol']}`);
    if (refused(req)) {
      wire.end('HTTP/1.1 403 Forbidden\r\ncontent-type: text/plain\r\ncontent-length: 10\r\n\r\nForbidden\n');
      return;
    }
    const send = (frames) => {
      if (state.mode !== 'split') {
        wire.write(frames);
        return;
      }
      for (let i = 0; i < frames.length; i += 1) wire.write(frames.subarray(i, i + 1));
    };
    if (state.mode === 'silent') return;
    if (state.mode === 'plain') {
      wire.end('HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok');
      return;
    }
    if (state.mode === 'deny') {
      wire.end('HTTP/1.1 403 Forbidden\r\ncontent-type: text/plain\r\ncontent-length: 10\r\n\r\nForbidden\n');
      return;
    }
    const key = state.mode === 'badaccept' ? 'x' : req.headers['sec-websocket-key'];
    const accept = crypto.createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
    const protocol = state.mode === 'protocol' ? 'v5.channel.k8s.io' : 'v4.channel.k8s.io';
    const head = `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\nSec-WebSocket-Protocol: ${protocol}\r\n\r\n`;
    const port = Number(new URL(req.url, 'http://x').searchParams.get('ports'));
    const record = { url: req.url, received: [], closed: false };
    state.streams.push(record);
    // In 'late' mode nothing reaches the far end before the port header is sent, as on a real server, where the header
    // is always the first thing on each channel.
    let held = state.mode === 'late' ? [] : null;
    if (state.mode === 'late') {
      wire.write(head);
      setTimeout(() => {
        send(portHeader(port));
        for (const d of held) far?.write(d);
        held = null;
      }, 30);
    } else if (state.mode === 'garbage') {
      wire.write(Buffer.concat([Buffer.from(head), Buffer.from([0x82, 0x81, 1, 2, 3, 4, 5])]));
    } else if (state.mode === 'ping') {
      wire.write(Buffer.concat([Buffer.from(head), serverFrame(9, Buffer.from('hi')), serverFrame(1, Buffer.from('text')),
        serverFrame(2, Buffer.alloc(0)), portHeader(port)]));
    } else if (state.mode === 'channel3') {
      wire.write(Buffer.concat([Buffer.from(head), portHeader(port), channel(3, 'x')]));
    } else if (state.mode === 'stall') {
      wire.write(Buffer.concat([Buffer.from(head), portHeader(port)]));
      wire.pause();
      setTimeout(() => wire.destroy(), 300);
      return;
    } else {
      wire.write(head);
      send(portHeader(port));
    }
    if (state.mode === 'closer') {
      wire.allowHalfOpen = true;
      setTimeout(() => send(serverFrame(8, Buffer.from([0x03, 0xe8]))), 20);
    }
    if (state.mode === 'bare') {
      setTimeout(() => {
        send(channel(1, 'dial tcp4 127.0.0.1:1: connect: connection refused'));
        wire.end();
      }, 20);
    }
    if (state.mode === 'refused') {
      setTimeout(() => {
        send(channel(1, `error forwarding port ${port} to pod 0123abcd, uid : failed to connect to localhost:${port} inside namespace "/var/run/netns/cni-x": connect: connection refused`));
        send(serverFrame(8, Buffer.from([0x03, 0xe8])));
        wire.end();
      }, 20);
    }
    let far = null;
    if (state.mode === 'forward' || state.mode === 'split' || state.mode === 'late' || state.mode === 'ping') {
      far = net.connect(ports[port] ?? 1, '127.0.0.1');
      far.on('data', (d) => send(channel(0, d)));
      far.on('end', () => {
        send(serverFrame(8, Buffer.from([0x03, 0xe8])));
        wire.end();
      });
      far.on('error', () => wire.destroy());
    }
    let buffer = Buffer.alloc(0);
    wire.on('data', (d) => {
      const { frames, rest } = clientFrames(Buffer.concat([buffer, d]));
      buffer = rest;
      for (const f of frames) {
        if (!f.masked) state.unmasked = true;
        if (f.op === 8 && state.deaf) {
          record.closed = true;
        } else if (f.op === 8) {
          record.closed = true;
          state.closes.push(f.payload);
          far?.destroy();
          wire.end();
        } else if (f.op === 10) {
          state.pongs.push(f.payload.toString());
        } else if (f.op === 2) {
          record.received.push(f.payload);
          if (f.payload[0] === 0 && held !== null) held.push(f.payload.subarray(1));
          else if (f.payload[0] === 0) far?.write(f.payload.subarray(1));
        }
      }
    });
    wire.on('error', () => far?.destroy());
    wire.on('close', () => far?.destroy());
  });
  await new Promise((resolve) => server.listen(socket, resolve));
  return {
    socket,
    state,
    setMode(m) {
      state.mode = m;
    },
    close: () => new Promise((resolve) => {
      server.closeAllConnections();
      for (const wire of wires) wire.destroy();
      server.close(() => resolve());
    }),
  };
}
