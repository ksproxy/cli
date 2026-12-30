import fs from 'node:fs';
import net from 'node:net';
import { clip } from '../cli/text.js';
import { sayText } from '../texts/say.js';

export const MAX_CALL_BYTES = 256 * 1024;
// The longest answer line: 4 times the largest output limit of one stream, 4 MiB. answerCall keeps the line of a
// call within the same share of that call's own limit, 1 MiB for the default 256 KiB.
export const MAX_ANSWER_BYTES = 16 * 1024 * 1024;
export const MAX_CONNECTIONS = 64;
// A caller that asks for it (the field ackWaitMs, how long it waits at most) gets ACK_LINE as soon as the session has
// read its call, and answers with GO_LINE while it still waits; the session runs the call only on GO_LINE. So exactly
// one side audits a call: the session once it read GO, the caller (as not sent) when it sent none. A session that does
// this says callGo in session.json; an older ksproxy mcp asks for nothing and gets the answer line alone, as before.
export const ACK_LINE = '{"received":true}\n';
export const GO_LINE = '{"go":true}\n';
// How much longer than its caller the session waits for GO_LINE, so that a GO the caller sent always arrives in time.
export const GO_MARGIN_MS = 5000;
// The longest wait a caller may ask for: the longest time limit of a call and the margin of ksproxy mcp, rounded up.
export const MAX_ACK_WAIT_MS = 700000;
// At a stop, how long the session waits for the GO of a call that was acknowledged, so that a GO already sent runs its
// call, with the stopped signal, and its handler audits it.
export const STOP_GO_WAIT_MS = 200;

// How long the caller of a request line waits at most, when the line is a call and asks for an acknowledgement, or
// null: a line that is not a call is never acknowledged, so it cannot hold a place while it waits for a GO.
function ackWaitOf(line) {
  try {
    const request = JSON.parse(line);
    const wait = request?.ackWaitMs;
    return validCall(request) && Number.isFinite(wait) && wait > 0 ? Math.min(wait, MAX_ACK_WAIT_MS) : null;
  } catch {
    return null;
  }
}

// Every way a brokered call can fail ends in one of these texts, and nothing else of the failure is shown.
export const CALL_FAILED = {
  noAnswer: 'the session did not answer',
  timedOut: sayText('rsnSessionSlow'),
  unsendable: 'the call could not be sent',
  replyTooLarge: 'the answer is too large',
  badReply: 'the answer could not be read',
  badRequest: 'the call could not be read',
  failed: 'the call failed inside the session',
  notOpen: 'this target is not open in the session',
};

export function callRefusal(why, word, name) {
  const where = word === undefined ? '' : ` (${word} ${clip(name, 64)})`;
  return { text: `REFUSED${where}: ${why}`, isError: true };
}

function validCall(request) {
  return request !== null && typeof request === 'object' && !Array.isArray(request)
    && typeof request.kind === 'string'
    && typeof request.name === 'string'
    && Object.hasOwn(request, 'input')
    && Number.isInteger(request.timeoutSeconds) && request.timeoutSeconds >= 1 && request.timeoutSeconds <= 600;
}

function validAnswer(answer) {
  return answer !== null && typeof answer === 'object' && typeof answer.text === 'string' && typeof answer.isError === 'boolean';
}

// The size in bytes of the line that carries the answer: its text and isError as JSON, and the newline.
export function answerBytes(answer) {
  return Buffer.byteLength(JSON.stringify({ text: answer.text, isError: answer.isError })) + 1;
}

// The one line the server writes back: the answer, or a fixed refusal when it is not an answer or is too large.
// answerCall keeps its answers within MAX_ANSWER_BYTES, so the second refusal is only for another handler.
function answerLine(answer) {
  if (!validAnswer(answer)) return `${JSON.stringify(callRefusal(CALL_FAILED.failed))}\n`;
  if (answerBytes(answer) > MAX_ANSWER_BYTES) return `${JSON.stringify(callRefusal(CALL_FAILED.replyTooLarge))}\n`;
  return `${JSON.stringify({ text: answer.text, isError: answer.isError })}\n`;
}

// The server writes the answer and closes the connection itself once it is sent, without waiting for the client
// to close its side; a client that does not read the answer is dropped waitMs later. So no connection that has
// had its answer keeps a place among the MAX_CONNECTIONS. A connection that is already destroyed (a stop, or a client
// that left) gets nothing and starts no timer.
export function sendAndClose(conn, line, waitMs) {
  if (conn.destroyed) return;
  const drop = setTimeout(() => conn.destroy(), waitMs);
  conn.on('close', () => clearTimeout(drop));
  conn.end(line, () => conn.destroy());
}

async function settle(handle, line, signal) {
  let request;
  try {
    request = JSON.parse(line);
  } catch {
    return callRefusal(CALL_FAILED.badRequest);
  }
  if (!validCall(request)) return callRefusal(CALL_FAILED.badRequest);
  try {
    return await handle({
      kind: request.kind,
      name: request.name,
      input: request.input,
      timeoutSeconds: request.timeoutSeconds,
      ...(Object.hasOwn(request, 'origin') ? { origin: request.origin } : {}),
    }, signal);
  } catch {
    return null;
  }
}

export function startCallServer({
  socket, handle, requestTimeoutMs = 5000, goMarginMs = GO_MARGIN_MS,
}) {
  const open = new Set();
  const stopper = new AbortController();
  // The connections acknowledged and waiting for their GO, and what a stop does once none waits.
  const waiting = new Set();
  let stopNow = null;
  const decided = (conn) => {
    waiting.delete(conn);
    if (stopNow !== null && waiting.size === 0) stopNow();
  };

  const server = net.createServer((conn) => {
    open.add(conn);
    let buffered = '';
    conn.setEncoding('utf8');
    const deadline = setTimeout(() => conn.destroy(), requestTimeoutMs);
    conn.on('error', () => {});
    conn.on('close', () => {
      clearTimeout(deadline);
      open.delete(conn);
    });
    const onData = (chunk) => {
      buffered += chunk;
      const end = buffered.indexOf('\n');
      if (Buffer.byteLength(end === -1 ? buffered : buffered.slice(0, end + 1)) > MAX_CALL_BYTES) {
        conn.destroy();
        return;
      }
      if (end === -1) return;
      conn.off('data', onData);
      clearTimeout(deadline);
      const line = buffered.slice(0, end);
      const run = () => settle(handle, line, stopper.signal).then((answer) => sendAndClose(conn, answerLine(answer), requestTimeoutMs));
      const wait = ackWaitOf(line);
      if (wait === null) {
        run();
        return;
      }
      // During a stop no call is acknowledged: its caller then audits it as not sent.
      if (stopper.signal.aborted) {
        conn.destroy();
        return;
      }
      // ACK_LINE now; the call runs only on GO_LINE, the next line. Without it within the caller's wait and goMarginMs,
      // one more turn of the loop first, so that a GO already waiting is read, the call is dropped unrun: the caller
      // audits it as not sent. Anything else than GO_LINE drops it too.
      let rest = buffered.slice(end + 1);
      let done = false;
      const decide = (go) => {
        if (done) return;
        done = true;
        clearTimeout(giveUp);
        conn.off('data', onGo);
        decided(conn);
        if (go) run();
        else conn.destroy();
      };
      const giveUp = setTimeout(() => setImmediate(() => decide(false)), wait + goMarginMs);
      const onGo = (chunk) => {
        rest += chunk;
        const stop = rest.indexOf('\n');
        if (stop !== -1) decide(rest.slice(0, stop + 1) === GO_LINE);
        else if (rest.length >= GO_LINE.length) decide(false);
      };
      waiting.add(conn);
      conn.on('close', () => decide(false));
      conn.on('data', onGo);
      conn.write(ACK_LINE);
      onGo('');
    };
    conn.on('data', onData);
  });
  server.maxConnections = MAX_CONNECTIONS;

  return new Promise((resolve, reject) => {
    fs.rmSync(socket, { force: true });
    server.once('error', reject);
    server.listen(socket, () => {
      try {
        fs.chmodSync(socket, 0o600);
      } catch (err) {
        server.close(() => reject(err));
        return;
      }
      resolve({
        close: () => new Promise((done) => {
          stopper.abort();
          // No new connection from now on; the callback comes once every connection is closed.
          server.close(() => {
            fs.rmSync(socket, { force: true });
            done();
          });
          let stopped = false;
          stopNow = () => {
            if (stopped) return;
            stopped = true;
            for (const conn of open) conn.destroy();
          };
          // A call acknowledged and waiting for its GO gets a short moment and then one more turn of the loop, so that a
          // GO already sent runs it, with the stopped signal, and its handler audits it, even when start was busy.
          if (waiting.size === 0) stopNow();
          else setTimeout(() => setImmediate(stopNow), STOP_GO_WAIT_MS);
        }),
      });
    });
  });
}

function readAnswer(text) {
  let answer;
  try {
    answer = JSON.parse(text);
  } catch {
    return null;
  }
  return validAnswer(answer) ? { text: answer.text, isError: answer.isError } : null;
}

// A refusal of a call that never reached the session, so the session cannot audit it: notSent tells the caller what to
// audit instead, the reason and its short text.
const notSentRefusal = (why, short, word, name) => ({ ...callRefusal(why, word, name), notSent: { reason: why, short } });

// acks: the session acknowledges a call that asks for it (session.json says callGo). Then the request carries
// ackWaitMs, GO_LINE answers the acknowledgement while the caller still waits, and a refusal before GO was sent is
// marked notSent too, as the session never runs a call without it; without acks, only a refusal before the connection
// opened is.
// leave: an AbortSignal of a caller that is about to end. Its abort ends the wait at once, as a session that does not
// answer does: no GO is sent after it, and a call whose GO was sent goes on in the session, which audits it.
export function askCall(socket, request, timeoutMs, word, { acks = false, leave } = {}) {
  const name = request?.name;
  const sent = acks ? { ...request, ackWaitMs: timeoutMs } : request;
  let line;
  try {
    line = `${JSON.stringify(sent)}\n`;
  } catch {
    return Promise.resolve(notSentRefusal(CALL_FAILED.unsendable, 'call not sent', word, name));
  }
  if (Buffer.byteLength(line) > MAX_CALL_BYTES) return Promise.resolve(notSentRefusal(CALL_FAILED.unsendable, 'call not sent', word, name));
  const started = performance.now();
  return new Promise((resolve) => {
    let buffered = '';
    let size = 0;
    let settled = false;
    let connected = false;
    // The session has the call: GO was sent, or an older session answered without an acknowledgement.
    let owned = false;
    const conn = net.connect(socket);
    const failed = (why, short) => ((!connected || (acks && !owned))
      ? notSentRefusal(why, short, word, name)
      : callRefusal(why, word, name));
    const finish = (value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      leave?.removeEventListener('abort', noAnswer);
      conn.destroy();
      resolve(value);
    };
    const noAnswer = () => finish(failed(CALL_FAILED.noAnswer, 'session did not answer'));
    // At the time limit the caller finishes and closes: it never sends GO after it, so the session never runs the call.
    const timer = setTimeout(() => finish(failed(CALL_FAILED.timedOut, 'session did not answer')), timeoutMs);
    conn.setEncoding('utf8');
    conn.on('error', noAnswer);
    conn.on('connect', () => {
      connected = true;
      conn.write(line);
    });
    // The decoder gives whole characters, so the bytes of the chunks add up to those of the text: each chunk is
    // counted once, and nothing is read past MAX_ANSWER_BYTES and one chunk.
    // With acks, the acknowledgement does not count toward the size of the answer.
    const limit = MAX_ANSWER_BYTES + (acks ? ACK_LINE.length : 0);
    conn.on('data', (chunk) => {
      buffered += chunk;
      size += Buffer.byteLength(chunk);
      if (acks && !owned) {
        if (buffered.startsWith(ACK_LINE)) {
          // An acknowledgement read after the time limit, by a caller that was frozen, gets no GO: the session has given
          // up on the call or will, and the caller audits it as not sent. Only this process's own clock is read.
          if (performance.now() - started >= timeoutMs) {
            finish(failed(CALL_FAILED.timedOut, 'session did not answer'));
            return;
          }
          owned = true;
          conn.write(GO_LINE);
        } else if (!ACK_LINE.startsWith(buffered)) {
          owned = true;
        }
      }
      if (size > limit) finish(callRefusal(CALL_FAILED.replyTooLarge, word, name));
    });
    conn.on('close', () => {
      const answer = buffered.startsWith(ACK_LINE) ? buffered.slice(ACK_LINE.length) : buffered;
      if (answer === '') {
        noAnswer();
        return;
      }
      finish(readAnswer(answer) ?? callRefusal(CALL_FAILED.badReply, word, name));
    });
    if (leave?.aborted) noAnswer();
    else leave?.addEventListener('abort', noAnswer, { once: true });
  });
}

// Whether something accepts a connection on the socket; the connection is closed at once.
export function callSocketOpen(socket) {
  return new Promise((resolve) => {
    const conn = net.connect(socket);
    conn.on('connect', () => {
      conn.destroy();
      resolve(true);
    });
    conn.on('error', () => resolve(false));
  });
}
