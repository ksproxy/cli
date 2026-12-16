import childProcess from 'node:child_process';
import { openPage } from '../../src/web/process.js';

// A stand-in for ksproxy start in the tests of src/web/process.js: it opens a page and then does what its mode says.
// Arguments: MODE and the code folder of the page (empty: ksproxy's own). It writes JSON lines on standard output;
// the first is { spawned: PID } of the page.
//   hold    writes the address and waits for ever, until the test ends it (kill -9)
//   sigint  waits; at SIGINT says whether the page still runs and whether onEnd came, closes the page and ends
//   wait    the page never gives its address; a SIGINT ends this process during the wait
//   stop    stops the page with SIGSTOP, closes it, and then ends by itself: nothing may hold it
//   epipe   50 times: a page that ends at a random line while this process writes 1,000 lines
const [mode, codeDir] = process.argv.slice(2);
const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
let pid = null;
const spawn = (...args) => {
  const child = childProcess.spawn(...args);
  pid = child.pid;
  write({ spawned: pid });
  return child;
};
const options = { spawn, ...(codeDir ? { codeDir } : {}) };
// A process that runs and is no zombie: a page killed by the SIGINT would be one until it is reaped.
const alive = (n) => {
  try {
    process.kill(n, 0);
    return !childProcess.execFileSync('ps', ['-o', 'stat=', '-p', String(n)], { encoding: 'utf8' }).trim().startsWith('Z');
  } catch {
    return false;
  }
};

if (mode === 'hold') {
  const page = await openPage(options);
  write({ address: page.address ?? null, failed: page.failed ?? null });
  setInterval(() => {}, 1000);
} else if (mode === 'sigint') {
  let ended = 0;
  const page = await openPage({ ...options, onEnd: () => { ended += 1; } });
  // A page in the group of this process would have had the SIGINT too: look after a moment, then close it.
  process.on('SIGINT', () => {
    setTimeout(() => {
      const before = alive(pid);
      page.close();
      setTimeout(() => {
        write({ before, ended, after: alive(pid) });
        process.exit(0);
      }, 300);
    }, 200);
  });
  write({ address: page.address ?? null });
  setInterval(() => {}, 1000);
} else if (mode === 'wait') {
  await openPage({ ...options, readyMs: 60000 });
} else if (mode === 'stop') {
  const page = await openPage(options);
  process.kill(pid, 'SIGSTOP');
  const t = Date.now();
  page.send({ echo: 1 });
  page.close();
  write({ closeMs: Date.now() - t, address: page.address ?? null });
} else if (mode === 'epipe') {
  // The page and its pipes do not keep a process alive; start has its own handles, this stand-in this timer.
  const keep = setInterval(() => {}, 1000);
  let ends = 0;
  for (let run = 0; run < 50; run += 1) {
    let ended;
    const done = new Promise((resolve) => { ended = resolve; });
    const page = await openPage({ ...options, onEnd: () => { ends += 1; ended(); } });
    const at = Math.floor(Math.random() * 1000);
    for (let i = 0; i < 1000; i += 1) {
      page.send(i === at ? { exit: true } : { echo: 'x'.repeat(i % 20) });
      if (i % 100 === 0) await new Promise((resolve) => { setImmediate(resolve); });
    }
    await done;
    for (let i = 0; i < 100; i += 1) page.send({ echo: i });
    await new Promise((resolve) => { setTimeout(resolve, 5); });
    page.close();
  }
  write({ ends });
  clearInterval(keep);
}
