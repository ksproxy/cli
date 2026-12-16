import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { freePorts, makeWorld } from './start-helpers.js';

// The world of the tests of the port forwards of start and of ksproxy portforward: one entry of each of the four
// forms, through the fake ssh in stream mode and the fake kubectl with its stand-in API: through an existing ssh
// target, a new ssh server, an existing kubernetes target, and a new cluster (two entries of one kubeconfig, which share
// it). Every service is the loopback service of the test, at servicePort.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
export const NS = (ns) => `/api/v1/namespaces/${ns}`;
export const POD = (name) => ({
  metadata: { name },
  status: { phase: 'Running', conditions: [{ type: 'Ready', status: 'True' }] },
});
export const SERVICE = (app, port) => ({ spec: { selector: { app }, ports: [{ port, targetPort: port }] } });
export const pods = (ns, app) => `${NS(ns)}/pods?labelSelector=${encodeURIComponent(`app=${app}`)}`;
// The stand-in API of both clusters: each service has one ready pod, whose port is the loopback service of the test.
export const API = (port) => ({
  objects: {
    [`${NS('billing')}/services/billing-db`]: [200, SERVICE('billing-db', 5432)],
    [pods('billing', 'billing-db')]: [200, { items: [POD('billing-db-0')] }],
    [`${NS('reports')}/services/reports`]: [200, SERVICE('reports', 8080)],
    [pods('reports', 'reports')]: [200, { items: [POD('reports-0')] }],
    [`${NS('reports')}/services/reports-api`]: [200, SERVICE('reports-api', 8080)],
    [pods('reports', 'reports-api')]: [200, { items: [POD('reports-api-0')] }],
  },
  ports: { 5432: port, 8080: port },
});

// What may never show of the four entries: their "to", their servers, the kubeconfig of the new cluster and its tunnel.
export const HIDDEN = ['192.0.2.', 'bastion1', 'bastion2', 'web1.example.com', 'reports.yaml', '.svc', 'billing-db', '127.0.0.1:6443'];

export async function forwardWorld(servicePort, { extra = {}, forwards } = {}) {
  const w = await makeWorld({
    kubernetes: [{ name: 'k8s-dev', allow: ['get pods'] }],
    extraEnv: {
      [key('FAKE', 'SSH', 'STREAM', 'PORT')]: String(servicePort), [key('HEALTH', 'MS')]: '200', NO_COLOR: '1', ...extra,
    },
  });
  w.env[key('FAKE', 'SSH', 'PID', 'LOG')] = path.join(w.base, 'pids');
  w.env.KSPROXY_FAKE_KUBECTL_API_FILE = path.join(w.base, 'api.json');
  fs.writeFileSync(w.env.KSPROXY_FAKE_KUBECTL_API_FILE, JSON.stringify(API(servicePort)));
  w.reports = path.join(w.base, 'reports.yaml');
  fs.writeFileSync(w.reports, 'apiVersion: v1\n', { mode: 0o600 });
  w.ports = await freePorts(6);
  const file = path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  const tunnel = { host: 'bastion2.example.com', localPort: w.ports[5], remote: '127.0.0.1:6443' };
  raw.portforwards = forwards?.(w, tunnel) ?? {
    ssh: [
      {
        name: 'cache-route', target: 'web1', to: '192.0.2.30:6379', localPort: w.ports[0], description: 'the cache',
      },
      {
        name: 'orders', host: 'bastion1.example.com', to: '192.0.2.20:5432', localPort: w.ports[1],
      },
    ],
    kubernetes: [
      { name: 'billing', target: 'k8s-dev', to: 'billing-db.billing.svc:5432', localPort: w.ports[2] },
      {
        name: 'reports', kubeconfig: w.reports, tunnel, to: 'reports.reports.svc:8080', localPort: w.ports[3], description: 'the reports page',
      },
      {
        name: 'reports-api', kubeconfig: w.reports, tunnel, to: 'reports-api.reports.svc:8080', localPort: w.ports[4],
      },
    ],
  };
  fs.writeFileSync(file, JSON.stringify(raw));
  w.raw = raw;
  w.file = file;
  w.agentEnv = { ...w.env };
  return w;
}

export const ping = (port) => new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  socket.setTimeout(5000, () => socket.destroy(new Error(`port ${port}: no answer within 5000 ms`)));
  socket.once('data', (chunk) => {
    resolve(String(chunk));
    socket.destroy();
  });
  socket.once('error', reject);
  socket.write('PING\n');
});
