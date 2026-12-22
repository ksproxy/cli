#!/usr/bin/env node
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';

const argv = process.argv.slice(2);

if (process.env.KSPROXY_FAKE_KUBECTL_ENV_LOG) {
  fs.appendFileSync(process.env.KSPROXY_FAKE_KUBECTL_ENV_LOG, `${JSON.stringify({ argv, env: process.env })}\n`);
}

// With KSPROXY_FAKE_KUBECTL_BROWSER a proxy starts a program of its own, in its process group, as a login of a
// kubeconfig opens a browser, and adds the pid of that program as a line to the file it names. The program ends by
// itself after 10 minutes, as the proxy does.
function openBrowser() {
  if (!process.env.KSPROXY_FAKE_KUBECTL_BROWSER) return;
  const browser = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 600000)'], { stdio: 'ignore' });
  fs.appendFileSync(process.env.KSPROXY_FAKE_KUBECTL_BROWSER, `${browser.pid}\n`);
}

const unixArg = argv.find((a) => a.startsWith('--unix-socket='));
// config view -o json, with KSPROXY_FAKE_KUBECTL_VIEW: the file that --kubeconfig names, printed as it is, so that a
// test writes the JSON of a kubeconfig as its content. With KSPROXY_FAKE_KUBECTL_KEY_LOG, each proxy adds a line with
// the path of its kubeconfig, its mode and content.
if (argv[0] === 'config' && argv[1] === 'view' && process.env.KSPROXY_FAKE_KUBECTL_VIEW) {
  process.stdout.write(fs.readFileSync(argv[argv.indexOf('--kubeconfig') + 1], 'utf8'), () => process.exit(0));
  await new Promise(() => {});
}
if (argv.includes('proxy') && process.env.KSPROXY_FAKE_KUBECTL_KEY_LOG) {
  const file = argv[argv.indexOf('--kubeconfig') + 1];
  fs.appendFileSync(process.env.KSPROXY_FAKE_KUBECTL_KEY_LOG, `${JSON.stringify({ file, mode: fs.statSync(file).mode & 0o777, content: fs.readFileSync(file, 'utf8') })}\n`);
}

if (argv.includes('proxy') && unixArg !== undefined) {
  // The proxy of the port forwards: the fake API server of fake-kube-api.js on the socket file, with the paths of
  // --accept-paths and the methods of --reject-methods as kubectl proxy keeps them. KSPROXY_FAKE_KUBECTL_API is the
  // JSON of its objects, ports and mode; KSPROXY_FAKE_KUBECTL_SLOW waits that many ms before it listens, and
  // KSPROXY_FAKE_KUBECTL_EXIT makes it exit at once with that code, after it wrote KSPROXY_FAKE_KUBECTL_SAY to stderr.
  if (process.env.KSPROXY_FAKE_KUBECTL_EXIT) {
    process.stderr.write(process.env.KSPROXY_FAKE_KUBECTL_SAY ?? '');
    process.exit(Number(process.env.KSPROXY_FAKE_KUBECTL_EXIT));
  }
  const { serveFakeApi } = await import('./fake-kube-api.js');
  const value = (name) => argv.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3);
  // KSPROXY_FAKE_KUBECTL_API_FILE, when set, names a file of that JSON, read when the proxy starts, so that a test can
  // change it between two starts of the proxy.
  const file = process.env.KSPROXY_FAKE_KUBECTL_API_FILE;
  const config = JSON.parse(file === undefined ? process.env.KSPROXY_FAKE_KUBECTL_API ?? '{}' : fs.readFileSync(file, 'utf8'));
  const accept = value('accept-paths');
  const reject = value('reject-methods');
  await new Promise((resolve) => setTimeout(resolve, Number(process.env.KSPROXY_FAKE_KUBECTL_SLOW ?? 0)));
  fs.rmSync(unixArg.slice('--unix-socket='.length), { force: true });
  // GET /version answers as a cluster does, unless the objects say otherwise: the check of a cluster that is open for
  // the port forwards only. --accept-paths still decides whether it passes.
  const api = await serveFakeApi(unixArg.slice('--unix-socket='.length), {
    ...config,
    objects: { '/version': [200, { major: '1', minor: '31', gitVersion: 'v1.31.2' }], ...config.objects },
    accept: accept === undefined ? null : accept.split(',').map((re) => new RegExp(re)),
    rejectMethods: reject === undefined ? null : new RegExp(reject),
  });
  process.on('SIGTERM', () => {
    if (process.env.KSPROXY_FAKE_KUBECTL_IGNORE_TERM) return;
    api.close().then(() => process.exit(0));
  });
  // As the other proxy below: it leads a process group of its own, so it ends by itself after 10 minutes.
  setTimeout(() => process.exit(0), 600000).unref();
  openBrowser();
} else if (argv.includes('proxy')) {
  const portArg = argv.find((a) => a.startsWith('--port='));
  const port = Number(portArg.slice('--port='.length));
  const status = Number(process.env.KSPROXY_FAKE_KUBECTL_STATUS ?? 200);
  const hold = process.env.KSPROXY_FAKE_KUBECTL_HOLD;
  const holdAll = process.env.KSPROXY_FAKE_KUBECTL_HOLD_ALL;
  const signals = process.env.KSPROXY_FAKE_KUBECTL_SIGNALS;
  let versions = 0;
  const server = http.createServer((req, res) => {
    // With KSPROXY_FAKE_KUBECTL_HOLD, only the first GET /version is answered, the probe of open: every later one, the
    // doctor check, is held without an answer, and a line is added to the file it names. With
    // KSPROXY_FAKE_KUBECTL_HOLD_ALL every GET /version is held so, the probe of open too.
    if (req.url === '/version') versions += 1;
    if (holdAll && req.url === '/version') {
      fs.appendFileSync(holdAll, 'held\n');
      return;
    }
    if (hold && req.url === '/version' && versions > 1) {
      fs.appendFileSync(hold, 'held\n');
      return;
    }
    res.writeHead(status, { 'content-type': 'application/json' });
    // /version answers as a cluster does, for the doctor check; every other path answers {}.
    res.end(req.url === '/version' ? '{"major":"1","minor":"31","gitVersion":"v1.31.2"}' : '{}');
  });
  // With KSPROXY_FAKE_KUBECTL_NO_LISTEN the proxy runs but never listens, as one that is still starting.
  if (process.env.KSPROXY_FAKE_KUBECTL_NO_LISTEN) setInterval(() => {}, 60000);
  else server.listen(port, '127.0.0.1');
  // The proxy runs in a process group of its own, which the end of a test run does not reach: it ends by itself after
  // 10 minutes, so that a test that fails can never leave it behind for good.
  setTimeout(() => process.exit(0), 600000).unref();
  // With KSPROXY_FAKE_KUBECTL_SIGNALS a SIGINT or SIGTERM adds its name as a line to the file it names; a SIGINT then
  // ends the proxy, as it does without the setting. The line started comes first, once both are heard.
  if (signals) {
    process.on('SIGINT', () => {
      fs.appendFileSync(signals, 'SIGINT\n');
      process.exit(130);
    });
  }
  // With KSPROXY_FAKE_KUBECTL_IGNORE_TERM the proxy is one that is slow to close: it stays up after SIGTERM, so a
  // test that kills it at a close limit kills a running proxy, never one that is writing its coverage file as it exits.
  process.on('SIGTERM', () => {
    if (signals) fs.appendFileSync(signals, 'SIGTERM\n');
    if (process.env.KSPROXY_FAKE_KUBECTL_IGNORE_TERM) return;
    server.close();
    process.exit(0);
  });
  openBrowser();
  if (signals) fs.appendFileSync(signals, 'started\n');
} else if (argv.includes('--print-env')) {
  process.stdout.write(`ENV=${JSON.stringify(Object.keys(process.env).sort())}\nKUBERC=${process.env.KUBERC ?? 'unset'}\n`);
  process.exit(0);
} else if (process.env.KSPROXY_FAKE_KUBECTL_PID_LOG) {
  // A call that lasts: it writes its pid to the file named, for a test that ends it, and ends by itself after 10 s.
  fs.appendFileSync(process.env.KSPROXY_FAKE_KUBECTL_PID_LOG, `${process.pid}\n`);
  setTimeout(() => process.exit(0), 10000);
} else {
  process.stdout.write(JSON.stringify(argv));
  process.exit(Number(process.env.KSPROXY_FAKE_KUBECTL_EXIT ?? 0));
}
