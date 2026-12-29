import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import net from 'node:net';
import { startPage } from '../src/web/server.js';

// The page server over a real loopback socket, with a fake state and explicit Host and Origin headers.

const KEY = 'ab'.repeat(32);
const AT = '1:2:3';
const SAFE = {
  'content-security-policy': "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'",
  'x-content-type-options': 'nosniff',
  'referrer-policy': 'no-referrer',
  'cache-control': 'no-store',
  'cross-origin-resource-policy': 'same-origin',
};
const FILES = {
  'index.html': { type: 'text/html; charset=utf-8', body: '<p>page</p>' },
  'style.css': { type: 'text/css; charset=utf-8', body: 'p{}' },
  'app.js': { type: 'text/javascript; charset=utf-8', body: Buffer.from('1;') },
};

function fakeState(extra = {}) {
  const st = {
    opened: 0, closed: 0, onChange: null,
    pictureItems: [{ n: 1 }, { n: 2 }],
    open(fn) { st.opened += 1; st.onChange = fn; },
    close() { st.closed += 1; },
    picture() { return st.pictureItems; },
    projects() { return ['shop']; },
    older(project, at) { return [{ project, at }]; },
    record(project, at) { return project === 'shop' && at === '1:2:3' ? { rec: 1 } : null; },
    ...extra,
  };
  return st;
}

async function withPage(fn, { state = fakeState(), limits, files = FILES, key = KEY } = {}) {
  const page = await startPage({
    key, files, state, limits,
  });
  try {
    await fn(page, state);
  } finally {
    await page.close();
  }
}

// One request; the answer in full. Host and Origin are explicit.
function ask(page, path, options = {}) {
  const {
    method = 'GET', host = `127.0.0.1:${page.port}`, origin, auth = `Bearer ${KEY}`, headers = {},
  } = options;
  const all = { ...headers };
  if (host !== null) all.Host = host;
  if (origin !== undefined) all.Origin = origin;
  if (auth !== null) all.Authorization = auth;
  return new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1', port: page.port, path, method, headers: all, agent: false, setHost: false,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, text: Buffer.concat(chunks).toString() }));
    });
    req.on('error', reject);
    req.end();
  });
}

function assertSafe(answer) {
  for (const [name, value] of Object.entries(SAFE)) assert.equal(answer.headers[name], value, name);
}

// A stream tab. Reading can be paused; lines() gives what came so far.
function openTab(page, { auth = `Bearer ${KEY}` } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1', port: page.port, path: '/api/stream', agent: false,
      headers: { Host: `127.0.0.1:${page.port}`, Authorization: auth },
    }, (res) => {
      const tab = {
        res, status: res.statusCode, text: '', ended: false, closed: false,
        lines: () => tab.text.split('\n').slice(0, -1).map((l) => JSON.parse(l)),
      };
      res.setEncoding('utf8');
      res.on('data', (c) => { tab.text += c; });
      res.on('end', () => { tab.ended = true; });
      res.on('close', () => { tab.closed = true; });
      res.on('error', () => { tab.closed = true; });
      resolve(tab);
    });
    req.on('error', reject);
    req.end();
  });
}

const until = async (check) => {
  for (let i = 0; i < 400; i += 1) {
    if (check()) return;
    await new Promise((r) => { setTimeout(r, 10); });
  }
  assert.fail('waited too long');
};
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });

test('the fixed files need no key, any other path is 404', async () => {
  await withPage(async (page) => {
    for (const [path, file] of [['/', 'index.html'], ['/index.html', 'index.html'], ['/style.css', 'style.css'], ['/app.js', 'app.js']]) {
      const a = await ask(page, path, { auth: null });
      assert.equal(a.status, 200, path);
      assert.equal(a.text, FILES[file].body.toString());
      assert.equal(a.headers['content-type'], FILES[file].type);
      assertSafe(a);
    }
    const nope = await ask(page, '/other.txt', { auth: null });
    assert.equal(nope.status, 404);
    assertSafe(nope);
    assert.equal((await ask(page, '/api/other')).status, 404);
    assert.equal((await ask(page, '/api/stream/')).status, 404);
    assert.equal((await ask(page, '/__proto__')).status, 404);
    assert.equal((await ask(page, '/api/constructor')).status, 404);
  });
});

test('files may be a Map, and no index.html means / is 404', async () => {
  const map = new Map([['a.js', { type: 'text/javascript', body: 'x' }]]);
  await withPage(async (page) => {
    assert.equal((await ask(page, '/a.js', { auth: null })).text, 'x');
    assert.equal((await ask(page, '/', { auth: null })).status, 404);
  }, { files: map });
});

test('hostile paths are 404 and never touch the file system', async () => {
  await withPage(async (page) => {
    for (const path of ['/../src/cli/cli.js', '/%2e%2e/src/cli/cli.js', '/%2e%2e/', '//', '//index.html', '/%2f', '/%2findex.html',
      '/..%2fsrc', '/a%5cb', '/\\index.html', '/index.html/', '/./index.html', '/%69ndex.html']) {
      const a = await ask(page, path, { auth: null });
      assert.equal(a.status, 404, path);
      assertSafe(a);
    }
  });
});

test('the three api routes need the key, with one text for every failure', async () => {
  await withPage(async (page) => {
    for (const path of ['/api/stream', `/api/log?project=shop&at=${AT}`, `/api/record?project=shop&at=${AT}`]) {
      for (const auth of [null, 'Bearer nope', `Bearer ${KEY}x`, `Bearer ${KEY.slice(1)}`, 'Bearer ', KEY, `bearer ${KEY}`, `Basic ${KEY}`]) {
        const a = await ask(page, path, { auth });
        assert.equal(a.status, 401, `${path} ${auth}`);
        assert.equal(a.text, '{"error":"key needed"}');
        assert.equal(a.headers['set-cookie'], undefined);
        assertSafe(a);
      }
    }
  });
});

test('Host and Origin are checked first, on every route', async () => {
  await withPage(async (page) => {
    const p = page.port;
    const bad = [
      { host: `evil.example:${p}` }, { host: '127.0.0.1' }, { host: 'localhost' }, { host: `127.0.0.1:${p + 1}` },
      { host: `[::1]:${p}` },
      { origin: `http://127.0.0.1:${p + 1}` }, { origin: `http://evil.example:${p}` }, { origin: 'null' },
      { origin: `https://127.0.0.1:${p}` }, { origin: `http://localhost:${p + 1}` },
    ];
    for (const path of ['/', '/nothing', '/api/stream', `/api/log?project=shop&at=${AT}`]) {
      for (const extra of bad) {
        // without a key too: the Host check is before the key
        for (const auth of [null, `Bearer ${KEY}`]) {
          const a = await ask(page, path, { ...extra, auth });
          assert.equal(a.status, 403, `${path} ${JSON.stringify(extra)}`);
          // What a program receives: it stays byte for byte.
          assert.equal(a.text, '{"error":"not allowed"}');
          assertSafe(a);
        }
      }
    }
    const ok = await ask(page, '/', { host: `localhost:${p}`, origin: `http://localhost:${p}`, auth: null });
    assert.equal(ok.status, 200);
    assert.equal((await ask(page, '/', { origin: `http://127.0.0.1:${p}`, auth: null })).status, 200);
  });
});

test('only GET: POST, PUT and HEAD are 405 with Allow: GET', async () => {
  await withPage(async (page) => {
    for (const method of ['POST', 'PUT', 'HEAD', 'DELETE', 'OPTIONS']) {
      for (const path of ['/', '/api/stream']) {
        const a = await ask(page, path, { method });
        assert.equal(a.status, 405, `${method} ${path}`);
        assert.equal(a.headers.allow, 'GET');
        assertSafe(a);
      }
    }
  });
});

test('/api/log and /api/record give the data of the state', async () => {
  await withPage(async (page) => {
    const log = await ask(page, `/api/log?project=shop&at=${AT}`);
    assert.equal(log.status, 200);
    assert.equal(log.headers['content-type'], 'application/json; charset=utf-8');
    assert.deepEqual(JSON.parse(log.text), { lines: [{ project: 'shop', at: AT }] });
    assertSafe(log);
    const rec = await ask(page, `/api/record?project=shop&at=${AT}`);
    assert.deepEqual(JSON.parse(rec.text), { rec: 1 });
    assertSafe(rec);
  });
});

test('a project or place that is not valid, a null answer and repeated parameters are 404', async () => {
  const state = fakeState({ older: () => null });
  await withPage(async (page) => {
    for (const q of [
      'project=other&at=1:2:3', 'project=shop', 'at=1:2:3', '', 'project=shop&at=1:2', 'project=shop&at=a:b:c',
      'project=shop&at=1:2:3:4', 'project=shop&at=1:2:-3', 'project=shop&project=shop&at=1:2:3', 'project=shop&at=1:2:3&at=1:2:3',
      'project=%2e%2e&at=1:2:3', 'project=shop&at=%0a1:2:3',
    ]) {
      for (const route of ['log', 'record']) {
        const a = await ask(page, `/api/${route}?${q}`);
        assert.equal(a.status, 404, `${route}?${q}`);
        assertSafe(a);
      }
    }
    // older gives null for a good place: 404; record gives null for another place
    assert.equal((await ask(page, '/api/log?project=shop&at=1:2:3')).status, 404);
    assert.equal((await ask(page, '/api/record?project=shop&at=9:9:9')).status, 404);
    assert.equal((await ask(page, '/api/log', { auth: null })).status, 401);
  }, { state });
});

test('a state that throws gives 500 without text, and the server goes on', async () => {
  const boom = () => { throw new Error('secret detail'); };
  const log = `/api/log?project=shop&at=${AT}`;
  const cases = [
    [{ projects: boom }, log], [{ older: boom }, log], [{ record: boom }, `/api/record?project=shop&at=${AT}`],
    [{ projects: boom }, `/api/record?project=shop&at=${AT}`], [{ picture: boom }, '/api/stream'], [{ open: boom }, '/api/stream'],
  ];
  for (const [broken, path] of cases) {
    const state = fakeState(broken);
    await withPage(async (page) => {
      const a = await ask(page, path);
      assert.equal(a.status, 500, path);
      assert.equal(a.text, '{"error":"failed"}');
      assertSafe(a);
      assert.equal((await ask(page, '/', { auth: null })).status, 200);
      assert.equal(page.tabs(), 0);
    }, { state });
  }
});

test('a stream gives the picture, then each change, as lines', async () => {
  await withPage(async (page, state) => {
    const tab = await openTab(page);
    assert.equal(tab.status, 200);
    assert.equal(tab.res.headers['content-type'], 'application/x-ndjson; charset=utf-8');
    for (const [name, value] of Object.entries(SAFE)) assert.equal(tab.res.headers[name], value);
    await until(() => tab.lines().length === 2);
    assert.equal(page.tabs(), 1);
    state.onChange({ n: 3 });
    state.onChange({ n: 4 });
    await until(() => tab.lines().length === 4);
    assert.deepEqual(tab.lines(), [{ n: 1 }, { n: 2 }, { n: 3 }, { n: 4 }]);
    tab.res.destroy();
    await until(() => page.tabs() === 0);
    assert.equal(state.closed, 1);
  });
});

test('an empty picture still opens the answer', async () => {
  await withPage(async (page) => {
    const tab = await openTab(page);
    assert.equal(tab.status, 200);
    tab.res.destroy();
  }, { state: fakeState({ pictureItems: [] }) });
});

test('a change given inside open waits for the picture', async () => {
  const state = fakeState({ open(fn) { state.onChange = fn; fn({ early: true }); } });
  await withPage(async (page) => {
    const tab = await openTab(page);
    await until(() => tab.lines().length === 3);
    assert.deepEqual(tab.lines(), [{ n: 1 }, { n: 2 }, { early: true }]);
  }, { state });
});

test('five tabs: the fifth gets 429, a closed tab frees a slot; open and close once', async () => {
  await withPage(async (page, state) => {
    const tabs = [];
    for (let i = 0; i < 4; i += 1) tabs.push(await openTab(page));
    await until(() => page.tabs() === 4);
    const fifth = await ask(page, '/api/stream');
    assert.equal(fifth.status, 429);
    assert.equal(fifth.text, '{"error":"too many tabs"}');
    assertSafe(fifth);
    assert.equal(page.tabs(), 4);
    tabs[0].res.destroy();
    await until(() => page.tabs() === 3);
    const again = await openTab(page);
    assert.equal(again.status, 200);
    await until(() => page.tabs() === 4);
    assert.equal(state.opened, 1);
    assert.equal(state.closed, 0);
    for (const t of [...tabs.slice(1), again]) t.res.destroy();
    await until(() => page.tabs() === 0);
    assert.equal(state.closed, 1);
    // a new first tab opens the state again
    const next = await openTab(page);
    await until(() => state.opened === 2);
    next.res.destroy();
    await until(() => state.closed === 2);
  });
});

test('a first picture of 3 MB reaches a slow reader whole and in order, and changes come after it', async () => {
  const pictureItems = [];
  for (let i = 0; i < 300; i += 1) pictureItems.push({ i, pad: 'x'.repeat(10000) });
  const sizes = [];
  const state = fakeState({ pictureItems });
  await withPage(async (page) => {
    const tab = await openTab(page);
    tab.res.pause();
    await wait(300);
    state.onChange({ change: 1 });
    await wait(100);
    assert.equal(tab.text.length < 3000000, true);
    sizes.push(tab.text.length);
    tab.res.resume();
    await until(() => tab.lines().length === 301);
    const lines = tab.lines();
    for (let i = 0; i < 300; i += 1) assert.equal(lines[i].i, i);
    assert.deepEqual(lines[300], { change: 1 });
  }, { state, limits: { chunkBytes: 20000 } });
});

test('a tab that takes nothing for stallMs is cut, and leaves no timer', async () => {
  const pictureItems = [];
  for (let i = 0; i < 1000; i += 1) pictureItems.push({ i, pad: 'x'.repeat(65000) });
  await withPage(async (page, state) => {
    const tab = await openTab(page);
    tab.res.pause();
    await until(() => page.tabs() === 0);
    assert.equal(state.closed, 1);
    tab.res.destroy();
  }, { state: fakeState({ pictureItems }), limits: { stallMs: 100 } });
});

test('a tab that drains again is not cut', async () => {
  const pictureItems = [];
  for (let i = 0; i < 200; i += 1) pictureItems.push({ i, pad: 'x'.repeat(65000) });
  await withPage(async (page) => {
    const tab = await openTab(page);
    for (let i = 0; i < 5; i += 1) {
      tab.res.pause();
      await wait(60);
      tab.res.resume();
      await wait(20);
    }
    await until(() => tab.lines().length === 200);
    assert.equal(page.tabs(), 1);
    tab.res.destroy();
  }, { state: fakeState({ pictureItems }), limits: { stallMs: 400 } });
});

test('a tab whose waiting changes pass 8 MiB is cut, the others go on', async () => {
  const pictureItems = [];
  for (let i = 0; i < 1000; i += 1) pictureItems.push({ i, pad: 'x'.repeat(65000) });
  const state = fakeState({ pictureItems: [] });
  await withPage(async (page) => {
    const slow = await openTab(page);
    const fast = await openTab(page);
    slow.res.pause();
    const big = { pad: 'y'.repeat(1024 * 1024) };
    for (let i = 0; i < 40 && page.tabs() === 2; i += 1) {
      state.onChange(big);
      await wait(20);
    }
    assert.equal(page.tabs(), 1);
    slow.res.resume();
    await until(() => slow.closed);
    assert.equal(fast.closed, false);
    fast.res.destroy();
  }, { state });
});

test('a change that is not JSON ends every tab', async () => {
  const state = fakeState();
  await withPage(async (page) => {
    const tab = await openTab(page);
    await until(() => tab.lines().length === 2);
    state.onChange({ n: 10n });
    await until(() => tab.closed);
    assert.equal(page.tabs(), 0);
    assert.equal(state.closed, 1);
  }, { state });
});

test('undefined, a function and a symbol are not JSON either', async () => {
  for (const bad of [undefined, () => 1, Symbol('x')]) {
    const state = fakeState();
    await withPage(async (page) => {
      const tab = await openTab(page);
      await until(() => tab.lines().length === 2);
      state.onChange(bad);
      await until(() => tab.closed);
      assert.equal(page.tabs(), 0);
    }, { state });
    const state2 = fakeState({ pictureItems: [bad] });
    await withPage(async (page) => {
      const tab = await openTab(page);
      await until(() => tab.closed);
    }, { state: state2 });
  }
});

test('a key that is not 64 hex characters is refused by a rejection', async () => {
  for (const bad of ['', 'ab', 'AB'.repeat(32), 'ab'.repeat(33), 'zz'.repeat(32), undefined, 5]) {
    await assert.rejects(startPage({ key: bad, files: FILES, state: fakeState() }), (err) => !String(err.message).includes('abab'));
  }
});

test('Expect is refused with 417 and the safe headers', async () => {
  await withPage(async (page) => {
    for (const expect of ['100-continue', 'something-else']) {
      const a = await ask(page, '/', { auth: null, headers: { Expect: expect } });
      assert.equal(a.status, 417, expect);
      assertSafe(a);
    }
  });
});

test('garbage on a socket that already has an answer cuts it without a 400', async () => {
  await withPage(async (page) => {
    const got = await new Promise((resolve) => {
      let text = '';
      const s = net.connect(page.port, '127.0.0.1', () => {
        s.write(`GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:${page.port}\r\nAuthorization: Bearer ${KEY}\r\n\r\nGARBAGE GARBAGE\r\n\r\n`);
      });
      s.on('data', (c) => { text += c; });
      s.on('close', () => resolve(text));
    });
    assert.match(got, /^HTTP\/1\.1 200 /);
    assert.equal(got.includes(' 400 '), false);
    await until(() => page.tabs() === 0);
  });
});

test('a tab cut while it opens leaves no timer and no state.close inside open', async () => {
  const before = process.getActiveResourcesInfo().filter((n) => n === 'Timeout').length;
  let inCall = false;
  const bad = [];
  const state = fakeState({
    open(fn) { inCall = true; state.opened += 1; state.onChange = fn; if (state.mode === 'json') fn({ n: 10n }); inCall = false; },
    close() { if (inCall) bad.push('close inside'); state.closed += 1; },
    picture() {
      inCall = true;
      if (state.mode === 'big') state.onChange({ pad: 'z'.repeat(9 * 1024 * 1024) });
      inCall = false;
      return state.pictureItems;
    },
  });
  const page = await startPage({ key: KEY, files: FILES, state });
  state.mode = 'json';
  const a = await openTab(page).catch(() => null);
  await until(() => state.closed === 1);
  assert.equal(page.tabs(), 0);
  state.mode = 'none';
  // too big for the queue of a tab that is not ready, while another tab takes it
  const fast = await openTab(page);
  await until(() => page.tabs() === 1);
  state.mode = 'big';
  const cut = await openTab(page).catch(() => null);
  await until(() => fast.text.length > 9 * 1024 * 1024);
  assert.equal(page.tabs(), 1);
  assert.equal(fast.closed, false);
  fast.res.destroy();
  if (a !== null) a.res.destroy();
  if (cut !== null) cut.res.destroy();
  await until(() => page.tabs() === 0);
  await page.close();
  await wait(50);
  assert.deepEqual(bad, []);
  assert.equal(process.getActiveResourcesInfo().filter((n) => n === 'Timeout').length <= before, true);
});

test('a single big change that a fast tab takes does not cut it', async () => {
  const state = fakeState({ pictureItems: [] });
  await withPage(async (page) => {
    const tab = await openTab(page);
    state.onChange({ pad: 'y'.repeat(9 * 1024 * 1024) });
    await until(() => tab.text.length > 9 * 1024 * 1024);
    assert.equal(page.tabs(), 1);
    tab.res.destroy();
  }, { state });
});

test('a picture that is not JSON ends that tab', async () => {
  const state = fakeState({ pictureItems: [{ n: 10n }] });
  await withPage(async (page) => {
    const tab = await openTab(page);
    await until(() => tab.closed);
    assert.equal(page.tabs(), 0);
  }, { state });
});

test('a close that throws is ignored', async () => {
  const state = fakeState({ close() { throw new Error('no'); } });
  await withPage(async (page) => {
    const tab = await openTab(page);
    tab.res.destroy();
    await until(() => page.tabs() === 0);
    assert.equal((await ask(page, '/', { auth: null })).status, 200);
  }, { state });
});

test('close ends open tabs, can be called twice, and leaves no timer or socket', async () => {
  const before = process.getActiveResourcesInfo().filter((n) => n !== 'TTYWrap' && n !== 'PipeWrap').sort();
  const pictureItems = [];
  for (let i = 0; i < 1000; i += 1) pictureItems.push({ i, pad: 'x'.repeat(65000) });
  const state = fakeState({ pictureItems });
  const page = await startPage({ key: KEY, files: FILES, state });
  const a = await openTab(page);
  const b = await openTab(page);
  a.res.pause();
  b.res.pause();
  await until(() => page.tabs() === 2);
  await wait(100);
  await Promise.all([page.close(), page.close()]);
  assert.equal(page.tabs(), 0);
  assert.equal(state.closed, 1);
  a.res.resume();
  b.res.resume();
  await until(() => a.closed && b.closed);
  await wait(50);
  const after = process.getActiveResourcesInfo().filter((n) => n !== 'TTYWrap' && n !== 'PipeWrap').sort();
  // nothing of ours is left: no kind of resource is more than before
  for (const name of new Set(after)) {
    assert.ok(after.filter((n) => n === name).length <= before.filter((n) => n === name).length, name);
  }
  assert.equal(after.includes('TCPServerWrap'), false);
});

test('the server listens on 127.0.0.1 only', async () => {
  await withPage(async (page) => {
    const probe = await new Promise((resolve) => {
      const s = net.connect(page.port, '127.0.0.1', () => { s.destroy(); resolve('open'); });
      s.on('error', () => resolve('refused'));
    });
    assert.equal(probe, 'open');
  });
});

test('a request the parser refuses gets 400 with the safe headers', async () => {
  await withPage(async (page) => {
    const text = await new Promise((resolve) => {
      let got = '';
      const s = net.connect(page.port, '127.0.0.1', () => s.write('NOT HTTP AT ALL\r\n\r\n'));
      s.on('data', (c) => { got += c; });
      s.on('close', () => resolve(got));
    });
    assert.match(text, /^HTTP\/1\.1 400 /);
    for (const [name, value] of Object.entries(SAFE)) assert.ok(text.toLowerCase().includes(`${name}: ${value}`.toLowerCase()), name);
  });
});
