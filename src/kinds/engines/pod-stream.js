import { createHash, randomBytes } from 'node:crypto';
import http from 'node:http';
import { Duplex } from 'node:stream';
import { sayText } from '../../texts/say.js';

// One stream to a port of a pod, through the kubectl proxy of the forwards on its socket file: the port-forward of the
// API server as a WebSocket with the protocol v4.channel.k8s.io. Each message starts with its channel: 0 the data, 1
// the errors; the server first sends the port, 2 bytes, on each of them. The trial on k3s v1.31 and v1.37 showed: the
// port often comes in the same packet as the answer to the upgrade; data sent before it is taken; there is no half
// close, since a close or an end of the socket drops what is still on the way; and a pod that goes ends the stream with
// a close. What the owner may see of a failure is one of the fixed texts of REASONS, never the text of the cluster,
// which can hold addresses, paths and the names of logins.

export const PROTOCOL = 'v4.channel.k8s.io';
const DATA = 0;
const ERRORS = 1;
// The largest message the server may send, also in pieces, and the largest piece of data in one message we send.
export const MAX_MESSAGE = 16 * 1024 * 1024;
export const MAX_SEND = 64 * 1024;
const ERROR_CAP = 4096;
// A ping is answered only while at most this many bytes wait to be sent, and only the latest one: a server that sends
// pings and never reads cannot make the pongs grow.
export const PONG_CAP = 64 * 1024;
// The time for the address of the pod and the upgrade, and for the close of the socket after the close message.
export const STREAM_OPEN_MS = 10000;
const CLOSE_GRACE_MS = 1000;

export const REASONS = Object.freeze({
  proxyGone: 'the kubectl proxy of the forwards does not answer',
  login: 'the login of the cluster was refused or failed',
  forbidden: sayText('rsnClusterForbidden'),
  notFound: 'the service or the pod was not found',
  externalName: 'the service is of the type ExternalName, which has no pod',
  noSelector: 'the service has no selector, so no pod',
  noPort: sayText('rsnNoServicePort'),
  noPod: 'the service has no ready pod',
  podNotRunning: 'the pod is not running',
  noNamedPort: 'the pod has no port of the name the service gives',
  refused: 'the pod refused the connection on that port',
  unreachable: 'the port of the pod could not be reached',
  upgrade: 'the cluster refused the stream',
  protocol: 'the cluster broke the stream protocol',
  answer: 'the cluster gave an answer that could not be read',
});

// The reason of a wait of ms that ended, which holds its length, so it is no constant of REASONS.
export const slowReason = (ms) => sayText('rsnClusterSlow', { n: ms / 1000 });

// Whether a reason is one of the fixed texts of this file: one of REASONS, or a slowReason.
export function isFixedReason(reason) {
  if (Object.values(REASONS).includes(reason)) return true;
  const ms = Number(/[0-9.]+/.exec(reason)?.[0]) * 1000;
  return ms > 0 && reason === slowReason(ms);
}

// A failure with one of the fixed reasons.
const failure = (reason) => Object.assign(new Error(reason), { fixed: true });

// What an error of a request through the socket file means: the proxy is gone, or a fixed reason it already has.
function reasonOf(err) {
  return err?.fixed === true ? err.message : REASONS.proxyGone;
}

// The fixed reason of an HTTP status from the proxy or the API server, or null for 2xx.
function statusReason(status) {
  if (status >= 200 && status < 300) return null;
  if (status === 401) return REASONS.login;
  if (status === 403) return REASONS.forbidden;
  if (status === 404) return REASONS.notFound;
  // kubectl proxy answers 500 when it could not get the credentials of its login.
  if (status === 500) return REASONS.login;
  return REASONS.answer;
}

// GET of a path of the API through the socket file, all of it within ms and until signal fires: the body read as JSON.
// A body cut off before its end is the proxy that went away. Throws a fixed failure.
export function apiGet(socket, path, ms = STREAM_OPEN_MS, signal = undefined) {
  return new Promise((resolve, reject) => {
    const late = AbortSignal.timeout(ms);
    const req = http.request({
      socketPath: socket,
      path,
      headers: { host: 'localhost', accept: 'application/json' },
      signal: signal === undefined ? late : AbortSignal.any([signal, late]),
    }, (res) => {
      const parts = [];
      let size = 0;
      res.on('data', (chunk) => {
        size += chunk.length;
        if (size > MAX_MESSAGE) {
          // Said first, so that the close that follows cannot give another reason.
          reject(failure(REASONS.answer));
          req.destroy();
          return;
        }
        parts.push(chunk);
      });
      res.on('close', () => {
        if (!res.complete) reject(failure(late.aborted ? slowReason(ms) : REASONS.proxyGone));
      });
      res.on('end', () => {
        const reason = statusReason(res.statusCode);
        if (reason !== null) {
          reject(failure(reason));
          return;
        }
        try {
          resolve(JSON.parse(Buffer.concat(parts).toString('utf8')));
        } catch {
          reject(failure(REASONS.answer));
        }
      });
    });
    req.on('error', (err) => reject(failure(late.aborted ? slowReason(ms) : reasonOf(err))));
    req.end();
  });
}

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

// Whether a pod can take a connection: running, ready, and not being deleted.
function ready(pod) {
  if (!isObject(pod) || !isObject(pod.status) || pod.status.phase !== 'Running' || isObject(pod.metadata) && pod.metadata.deletionTimestamp) return false;
  const conditions = Array.isArray(pod.status.conditions) ? pod.status.conditions : [];
  return conditions.some((c) => isObject(c) && c.type === 'Ready' && c.status === 'True');
}

// The port of a container of the pod that has this name, or null.
function namedPort(pod, name) {
  const containers = isObject(pod.spec) && Array.isArray(pod.spec.containers) ? pod.spec.containers : [];
  for (const container of containers) {
    const ports = isObject(container) && Array.isArray(container.ports) ? container.ports : [];
    const found = ports.find((p) => isObject(p) && p.name === name && Number.isInteger(p.containerPort));
    if (found !== undefined) return found.containerPort;
  }
  return null;
}

const enc = encodeURIComponent;

// The pod and its port for a place of an entry ({ namespace, service, pod?, port }), asked anew for each connection:
// a named pod must be running, and the port is its own; for a service, its port of that number gives the target port
// (a number, or a name looked up in the pod), and the first ready pod of its selector, by name, is taken. Gives
// { pod, port }; throws a fixed failure.
export async function findPod(socket, place, ms = STREAM_OPEN_MS, signal = undefined) {
  const ns = `/api/v1/namespaces/${enc(place.namespace)}`;
  if (place.pod !== undefined) {
    const pod = await apiGet(socket, `${ns}/pods/${enc(place.pod)}`, ms, signal);
    if (!isObject(pod) || !isObject(pod.status) || pod.status.phase !== 'Running') throw failure(REASONS.podNotRunning);
    return { pod: place.pod, port: place.port };
  }
  const service = await apiGet(socket, `${ns}/services/${enc(place.service)}`, ms, signal);
  const spec = isObject(service) && isObject(service.spec) ? service.spec : {};
  if (spec.type === 'ExternalName') throw failure(REASONS.externalName);
  if (!isObject(spec.selector) || Object.keys(spec.selector).length === 0) throw failure(REASONS.noSelector);
  const ports = Array.isArray(spec.ports) ? spec.ports : [];
  const port = ports.find((p) => isObject(p) && p.port === place.port);
  if (port === undefined) throw failure(REASONS.noPort);
  const selector = Object.entries(spec.selector).map(([k, v]) => `${k}=${v}`).join(',');
  const list = await apiGet(socket, `${ns}/pods?labelSelector=${enc(selector)}`, ms, signal);
  const pods = (isObject(list) && Array.isArray(list.items) ? list.items : []).filter(ready)
    .filter((p) => typeof p.metadata?.name === 'string')
    .sort((a, b) => (a.metadata.name > b.metadata.name) - (a.metadata.name < b.metadata.name));
  if (pods.length === 0) throw failure(REASONS.noPod);
  const target = port.targetPort ?? place.port;
  const number = typeof target === 'string' ? namedPort(pods[0], target) : target;
  if (!Number.isInteger(number) || number < 1 || number > 65535) throw failure(REASONS.noNamedPort);
  return { pod: pods[0].metadata.name, port: number };
}

// One frame of a client: FIN, the op code, the mask bit, the length in 1, 3 or 9 bytes, the mask, the masked payload.
export function clientFrame(op, payload, mask = randomBytes(4)) {
  const len = payload.length;
  let head;
  if (len < 126) {
    head = Buffer.from([0x80 | op, 0x80 | len]);
  } else if (len < 65536) {
    head = Buffer.from([0x80 | op, 0x80 | 126, len >> 8, len & 0xff]);
  } else {
    head = Buffer.alloc(10);
    head[0] = 0x80 | op;
    head[1] = 0x80 | 127;
    head.writeBigUInt64BE(BigInt(len), 2);
  }
  const body = Buffer.from(payload);
  for (let i = 0; i < body.length; i += 1) body[i] ^= mask[i & 3];
  return Buffer.concat([head, mask, body]);
}

// The reader of the frames of the server, in any pieces: push(chunk) gives the whole messages it completes, each
// { op, payload }, with the pieces of a message joined; control frames (close 8, ping 9, pong 10) come as they are.
// The chunks wait in a short list: a chunk is joined to the ones before it while it is at least half as long as the
// last of them, so that each is more than twice the next. A large frame is then copied a few times at most, and one
// that comes a byte at a time waits in a few buffers, not in one for each byte. The pieces of a message wait in a list
// of the same kind, and an empty piece is not kept, so that many small pieces take a few buffers. Throws a fixed
// failure for a masked frame, a reserved bit or op code, a message over MAX_MESSAGE (as soon as the head of its frame
// is read), a control frame in pieces or over 125 bytes, a continuation without a start and a new message before the
// last one ended.
// push.partial() says whether a frame or a message in pieces was begun and not ended; push.buffers() and push.pieces()
// how many buffers wait, for a test.
export function frameReader() {
  let chunks = [];
  let held = 0;
  // The bytes the next frame needs, as far as its head tells.
  let need = 2;
  let pieces = null;
  let pieceOp = 0;
  let pieceSize = 0;
  const keep = (list, chunk) => {
    let last = chunk;
    while (list.length > 0 && last.length * 2 >= list.at(-1).length) last = Buffer.concat([list.pop(), last]);
    list.push(last);
  };
  const push = (chunk) => {
    keep(chunks, chunk);
    held += chunk.length;
    const out = [];
    while (held >= need) {
      const buffer = chunks.length === 1 ? chunks[0] : Buffer.concat(chunks);
      chunks = [buffer];
      const fin = (buffer[0] & 0x80) !== 0;
      const op = buffer[0] & 0x0f;
      if ((buffer[0] & 0x70) !== 0 || (buffer[1] & 0x80) !== 0 || (op > 2 && op < 8) || op > 10) throw failure(REASONS.protocol);
      let len = buffer[1] & 0x7f;
      let at = 2;
      if (len === 126) {
        at = 4;
        if (held >= at) len = buffer.readUInt16BE(2);
      } else if (len === 127) {
        at = 10;
        if (held >= at) {
          const big = buffer.readBigUInt64BE(2);
          if (big > BigInt(MAX_MESSAGE)) throw failure(REASONS.protocol);
          len = Number(big);
        }
      }
      if (op >= 8 && (!fin || at > 2)) throw failure(REASONS.protocol);
      if (op === 0 && held >= at && pieceSize + len > MAX_MESSAGE) throw failure(REASONS.protocol);
      need = held < at ? at : at + len;
      if (held < need) break;
      const payload = buffer.subarray(at, need);
      chunks = [buffer.subarray(need)];
      held -= need;
      need = 2;
      if (op >= 8) {
        out.push({ op, payload });
      } else if (op === 0) {
        if (pieces === null) throw failure(REASONS.protocol);
        pieceSize += len;
        if (len > 0) keep(pieces, payload);
        if (fin) {
          out.push({ op: pieceOp, payload: Buffer.concat(pieces) });
          pieces = null;
        }
      } else if (pieces !== null) {
        throw failure(REASONS.protocol);
      } else if (fin) {
        out.push({ op, payload });
      } else {
        pieces = [payload];
        pieceOp = op;
        pieceSize = len;
      }
    }
    return out;
  };
  push.partial = () => held > 0 || pieces !== null;
  push.buffers = () => chunks.length;
  push.pieces = () => (pieces === null ? 0 : pieces.length);
  return push;
}

// The fixed reason of the text on the error channel.
export function errorReason(text) {
  return /connection refused/i.test(text) ? REASONS.refused : REASONS.unreachable;
}

// The upgrade to a stream of the port of the pod, until signal fires (the time limit of the stream fires it too): the
// socket and what came after the answer. The answer must name the protocol and carry the accept of our key. Throws a
// fixed failure.
function upgrade(socket, { pod, port, namespace }, signal) {
  const key = randomBytes(16).toString('base64');
  const accept = createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  return new Promise((resolve, reject) => {
    const req = http.request({
      socketPath: socket,
      path: `/api/v1/namespaces/${enc(namespace)}/pods/${enc(pod)}/portforward?ports=${port}`,
      headers: {
        host: 'localhost',
        connection: 'Upgrade',
        upgrade: 'websocket',
        'sec-websocket-version': '13',
        'sec-websocket-key': key,
        'sec-websocket-protocol': PROTOCOL,
      },
      signal,
    });
    req.on('response', (res) => {
      res.resume();
      reject(failure(statusReason(res.statusCode) ?? REASONS.upgrade));
    });
    req.on('upgrade', (res, wire, head) => {
      if (res.headers['sec-websocket-protocol'] !== PROTOCOL || res.headers['sec-websocket-accept'] !== accept) {
        wire.destroy();
        reject(failure(REASONS.upgrade));
        return;
      }
      wire.setTimeout(0);
      resolve({ wire, head });
    });
    req.on('error', (err) => reject(failure(reasonOf(err))));
    req.end();
  });
}

// A stream to the port of a pod, given at once: it waits for its far end (findPod, then the upgrade, within openMs), and
// what is written meanwhile waits too. 'connect' is emitted once the stream is up. The end of what is written does not
// close the stream (the protocol has no half close): it stays open until the far end closes or it is destroyed. A
// stream that fails, not destroyed by its user, sets stream.reason to a fixed text and is destroyed with that error.
// stream.exited is fulfilled with { reason } once its socket is gone. Destroying it sends a close and ends the socket,
// which is destroyed at once or after CLOSE_GRACE_MS. find and open (the upgrade) are given by a test only.
export function podStream(socket, place, { openMs = STREAM_OPEN_MS, find = findPod, open = upgrade } = {}) {
  let wire = null;
  let gone = false;
  let destroyed = false;
  const waiting = [];
  let drainWait = null;
  // The payload of the latest ping that is not answered yet, or null.
  let ping = null;
  const header = [0, 0];
  let errorText = '';
  let exited;
  const read = frameReader();
  // Ends the requests of findPod and of the upgrade when the stream is destroyed before it is up.
  const aborter = new AbortController();

  const sendData = (chunk) => {
    let ok = true;
    for (let i = 0; i < chunk.length; i += MAX_SEND) {
      ok = wire.write(clientFrame(2, Buffer.concat([Buffer.from([DATA]), chunk.subarray(i, i + MAX_SEND)])));
    }
    return ok;
  };
  const writeNow = (chunk, callback) => {
    if (gone || sendData(chunk)) {
      callback();
      return;
    }
    drainWait = callback;
  };

  const stream = new Duplex({
    write(chunk, encoding, callback) {
      if (wire === null && !gone) {
        waiting.push([chunk, callback]);
        return;
      }
      writeNow(chunk, callback);
    },
    final(callback) {
      callback();
    },
    read() {
      wire?.resume();
    },
    destroy(err, callback) {
      destroyed = true;
      aborter.abort();
      for (const [, cb] of waiting.splice(0)) cb();
      if (wire === null || gone) {
        gone = true;
        exited({ reason: stream.reason });
        callback(err);
        return;
      }
      const timer = setTimeout(() => wire.destroy(), CLOSE_GRACE_MS).unref();
      wire.once('close', () => {
        clearTimeout(timer);
        callback(err);
      });
      wire.end(clientFrame(8, Buffer.from([0x03, 0xe8])));
    },
  });
  stream.reason = null;
  stream.exited = new Promise((resolve) => {
    exited = resolve;
  });
  const fail = (reason) => {
    if (destroyed) return;
    stream.reason ??= reason;
    stream.destroy(new Error(stream.reason));
  };

  // Answers the latest ping, unless more than PONG_CAP bytes wait to be sent: then the drain answers it.
  const pong = () => {
    if (ping === null || wire.writableLength > PONG_CAP) return;
    const payload = ping;
    ping = null;
    wire.write(clientFrame(10, payload));
  };

  const onMessage = ({ op, payload }) => {
    if (op === 9) {
      ping = payload;
      pong();
      return;
    }
    if (op === 8) {
      // The close is answered with one of ours, and the socket is destroyed if the server does not end it.
      if (errorText !== '' && stream.reason === null) stream.reason = errorReason(errorText);
      wire.end(clientFrame(8, Buffer.alloc(0)));
      setTimeout(() => wire.destroy(), CLOSE_GRACE_MS).unref();
      return;
    }
    if (op !== 2 || payload.length === 0) return;
    const channel = payload[0];
    let body = payload.subarray(1);
    if (channel !== DATA && channel !== ERRORS) throw failure(REASONS.protocol);
    if (header[channel] < 2) {
      const take = Math.min(2 - header[channel], body.length);
      header[channel] += take;
      body = body.subarray(take);
    }
    if (body.length === 0) return;
    if (channel === ERRORS) {
      if (errorText.length < ERROR_CAP) errorText += body.toString('utf8').slice(0, ERROR_CAP);
      return;
    }
    if (!stream.push(body)) wire.pause();
  };

  const onData = (chunk) => {
    try {
      for (const message of read(chunk)) onMessage(message);
    } catch (err) {
      fail(reasonOf(err));
      wire.destroy();
    }
  };

  const begin = async () => {
    const timer = setTimeout(() => fail(slowReason(openMs)), openMs);
    let head;
    try {
      const found = await find(socket, place, openMs, aborter.signal);
      if (destroyed) return;
      const up = await open(socket, { ...found, namespace: place.namespace }, aborter.signal);
      if (destroyed) {
        up.wire.destroy();
        return;
      }
      ({ wire, head } = up);
    } catch (err) {
      fail(reasonOf(err));
      return;
    } finally {
      clearTimeout(timer);
    }
    wire.on('data', onData);
    wire.on('drain', () => {
      const callback = drainWait;
      drainWait = null;
      callback?.();
      pong();
    });
    wire.on('error', () => {});
    wire.on('close', () => {
      gone = true;
      const callback = drainWait;
      drainWait = null;
      callback?.();
      if (errorText !== '' && stream.reason === null) stream.reason = errorReason(errorText);
      // A socket that closes in the middle of a frame, or of a message in pieces, broke the protocol.
      if (stream.reason === null && !destroyed && read.partial()) stream.reason = REASONS.protocol;
      exited({ reason: stream.reason });
      if (destroyed) return;
      if (stream.reason !== null) stream.destroy(new Error(stream.reason));
      else stream.push(null);
    });
    for (const [chunk, callback] of waiting.splice(0)) writeNow(chunk, callback);
    if (head.length > 0) onData(head);
    // On the next turn, so that a listener that throws is not lost in this promise.
    process.nextTick(() => {
      if (!destroyed) stream.emit('connect');
    });
  };
  begin();
  return stream;
}
