// ksproxy start --web (docs/WEB.md): the page of a run, which only reads what start and ksproxy mcp write anyway. The
// checks show that its data needs the key and the right Host, that a call through ksproxy mcp comes as a log line
// within seconds, and that nothing the page sends holds a secret of the run or a host, address, port or user of a
// target. Then Ctrl-C ends start and the page process with it.
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { StdioClient, clip, processes, waitFor } from './lib.js';
import { SESSION_FOLDER, startWeb } from './session.js';
import { KAFKA_OWN_SERVER } from './kafka.js';

// One GET of the page server; headers may replace Host. Gives { status, text } when the answer ends, or, with
// stream, { status, text(), close() } as soon as the headers came.
function get(address, urlPath, headers, stream = false) {
  return new Promise((resolve, reject) => {
    const req = http.request(`http://${address}${urlPath}`, { method: 'GET', headers, timeout: 20000 }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (chunk) => { text += chunk; });
      res.on('error', () => {});
      if (stream) {
        resolve({ status: res.statusCode, text: () => text, close: () => req.destroy() });
      } else {
        res.on('end', () => resolve({ status: res.statusCode, text }));
      }
    });
    req.on('timeout', () => req.destroy(new Error(`no answer from ${address}${urlPath}`)));
    req.on('error', (err) => { if (!stream) reject(err); });
    req.end();
  });
}

// The words of the inventory that the page must not show: the authority of each url, the host of each target, the
// words of a tunnel, and each user. A bare host that is also the name of a target or of a kind is left out, as the page
// names those; the same host with its port is looked for all the same.
export function hostValues(inventory, targetNames) {
  const found = new Set();
  const walk = (value, key) => {
    if (Array.isArray(value)) {
      value.forEach((item) => walk(item, key));
    } else if (value !== null && typeof value === 'object') {
      Object.entries(value).forEach(([name, item]) => walk(item, name));
    } else if (typeof value === 'string' && ['host', 'url', 'baseUrl', 'bootstrap', 'jumps', 'user'].includes(key)) {
      found.add(value);
      const bare = value.replace(/^[a-z]+:\/\//, '').split('/')[0];
      const [login, hostPort] = bare.includes('@') ? bare.split('@') : [null, bare];
      if (login !== null) found.add(login);
      found.add(hostPort);
      found.add(hostPort.split(':')[0]);
    }
  };
  walk(inventory, '');
  const shown = new Set([...targetNames, ...Object.keys(inventory)]);
  return [...found].filter((word) => word.length > 0 && !shown.has(word) && !/^[a-z]+:\/\//.test(word));
}

// call is { tool, args, target }: one call through ksproxy mcp that must come as a log line of target. secrets is
// { name: value }; hosts is a list of words. Gives the text that the page sent, for the leak check of the run.
export async function webScenario({
  checks, env, call, secrets, hosts,
}) {
  checks.begin('web page: start --web');
  const web = await startWeb(env);
  const key = { Authorization: `Bearer ${web.key}` };
  const stream = await get(web.address, '/api/stream', key, true);
  try {
    const none = await get(web.address, '/api/stream', {});
    const wrong = await get(web.address, '/api/stream', { Authorization: 'Bearer ksp_wrong' });
    const host = await get(web.address, '/api/stream', { ...key, Host: 'web.example.test' });
    checks.check('the data of the page needs the key: none gives 401', none.status === 401, `${none.status} ${clip(none.text)}`);
    checks.check('the data of the page needs the key: a wrong key gives 401', wrong.status === 401, `${wrong.status} ${clip(wrong.text)}`);
    checks.check('the data of the page needs the right Host: another name gives 403', host.status === 403, `${host.status} ${clip(host.text)}`);
    checks.check('the key opens the stream, as ndjson', stream.status === 200, `${stream.status} ${clip(stream.text())}`);

    const config = JSON.parse(fs.readFileSync(path.join(SESSION_FOLDER, 'mcp.json'), 'utf8')).mcpServers.ksproxy;
    const agent = new StdioClient(config.command, config.args, { PATH: process.env.PATH, HOME: os.homedir() });
    await agent.request('initialize', {
      protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e-driver', version: '1.0' },
    });
    agent.notify('notifications/initialized');
    await waitFor(() => stream.text().includes('\n'), { ms: 10000, what: 'the first picture of the page' }).catch(() => {});
    const picture = stream.text().split('\n').filter(Boolean).length;
    const answer = await agent.call(call.tool, call.args);
    const logged = () => stream.text().split('\n').filter(Boolean).flatMap((line) => {
      try {
        return [JSON.parse(line)];
      } catch {
        return [];
      }
    }).filter((item) => item.t === 'log' && item.target === call.target);
    const line = await waitFor(() => logged()[0], { ms: 8000, what: 'the log line of the call' }).catch(() => undefined);
    checks.check('a call through ksproxy mcp comes to the page as a log line within seconds',
      !answer.isError && line !== undefined && picture > 0, `${clip(answer.text)}\nlines of the picture: ${picture}\n${clip(stream.text(), 1500)}`);
    await agent.close();

    const sent = stream.text();
    const seenSecrets = Object.entries(secrets).filter(([, value]) => sent.includes(value)).map(([name]) => name);
    checks.check(`the page sent none of the ${Object.keys(secrets).length} secret values of the run, nor its key`,
      seenSecrets.length === 0 && !sent.includes(web.key), `found: ${seenSecrets.join(', ')}`);
    const boundary = (word) => new RegExp(`(^|[^A-Za-z0-9_.-])${word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}($|[^A-Za-z0-9_-])`);
    // What the page shows as typed or as a label is not a leak: the one refusal of the run whose command holds the
    // broker's address (the agent typed it), and the kind labels (the kind of the elasticsearch targets is es, as one of
    // their hosts is). Nothing else is left out.
    const typed = `${KAFKA_OWN_SERVER}  [option set by ksproxy]`;
    const shown = sent.split('\n').map((row) => {
      try {
        const item = JSON.parse(row);
        return item.t === 'log' && item.command === typed ? JSON.stringify({ ...item, command: '' }) : row;
      } catch {
        return row;
      }
    }).join('\n').replace(/"kind":"[a-z-]{1,12}"/g, '"kind":""');
    const seenHosts = hosts.filter((word) => boundary(word).test(shown));
    checks.check(`the page sent none of the ${hosts.length} hosts, addresses, ports and users of the targets`,
      hosts.length > 0 && seenHosts.length === 0, `found: ${seenHosts.join(', ')}`);
    const kept = sent;
    stream.close();
    const how = await web.stop();
    checks.check('Ctrl-C on the terminal stops start with the page', how.code === 0, `start ended with ${JSON.stringify(how)}`);
    const pages = () => processes().filter((cmd) => cmd.includes('src/web/main.js'));
    const left = await waitFor(() => (pages().length === 0 ? [] : null), { ms: 10000, what: 'the page process to end' }).catch(pages);
    checks.check('the page process is gone', left.length === 0, left.join('\n'));
    return [web.output(), kept];
  } catch (err) {
    stream.close();
    await web.stop(5000).catch(() => {});
    throw err;
  }
}
