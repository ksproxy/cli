// Inventories for single steps that the other cases passed by: each is answered by Node (make.mjs targeted).

const secret = (key) => ({ from: 'secret', key });
const forwards = (section, targets = {}) => ({ ...targets, portforwards: section });
const cluster = (name, extra) => ({ name, to: `${name}.ns.svc:80`, ...extra });
const tunnel = (extra) => ({ host: 'bastion1', localPort: 16443, remote: '127.0.0.1:6443', ...extra });
const server = (name, extra) => ({ name, to: 'db1.example.com:5432', host: 'bastion1', ...extra });
const lax = ['StrictHostKeyChecking=no'];
const bash = (line) => ({ from: 'bash', args: line });
const behind = (name, extra) => ({ name, database: 'd', user: 'u', passwordEnv: 'PG_PASSWORD', allow: ['select 1'], host: 'db2.example.com', tunnel: { host: 'bastion1', ...extra } });

const own = (kinds, targets = {}) => ({ kinds, ...targets });
const shop = { shop: { program: 'shopctl' } };

export const TARGETED = [
  // The kinds of the owner: both forms, their variables, what they refuse.
  own({ shop: { program: 'shopctl', label: 'sh', description: 'the shop', args: ['--region', 'eu'], ping: 'status', pingEvery: 60 } }, { targets: { ssh: [], shop: [{ name: 'shop-eu', args: ['--json'], allow: ['orders list'], env: { A: { from: 'secret', key: 'SHOP_A' }, B: { fromEnv: 'SHOP_B' } } }] } }),
  own({ shop: { program: 'shopctl' }, dns: { program: 'dig' } }),
  own(shop, { shop: [{ name: 'shop-eu', credentials: { token: secret('T') } }] }),
  own(shop, { shop: [{ name: 'shop-eu', tunnel: { host: 'web1' } }] }),
  own(shop, { portforwards: { ssh: [server('f', {})] }, shop: [{ name: 'shop-eu', portforward: 'f' }] }),
  own(shop, { ssh: [{ name: 'shop-eu', host: 'web1.example.com' }], shop: [{ name: 'shop-eu' }] }),
  own(shop, { targets: {}, shop: [] }),
  own(shop, { targets: { shop: 'x' } }),
  own(shop, { secrets: { SHOP_B: { command: ['true'] } }, shop: [{ name: 'shop-eu', env: { B: { fromEnv: 'SHOP_B' } } }] }),
  own({ ssh: { program: 'x' } }),
  own({ Shop: { program: 'x' }, 1: { program: 'x' } }),
  own({ shop: { program: 'x', env: {} } }),
  own({ shop: {} }),
  { kinds: 'x' },
  // A refusal of a new cluster or server names the key of credentials that filled the field.
  forwards({ kubernetes: [cluster('r', { kubeconfig: '/k', tunnel: tunnel({ options: lax, credentials: { password: secret('P') } }) })] }),
  forwards({ ssh: [server('f', { options: lax, credentials: { password: secret('P') } })] }),
  // Two lines of bash are two kubeconfigs, one line twice is one.
  forwards({ kubernetes: [cluster('a', { credentials: { kubeconfig: bash('echo a') } }), cluster('b', { credentials: { kubeconfig: bash('echo b') }, tunnel: tunnel() })] }),
  forwards({ kubernetes: [cluster('a', { credentials: { kubeconfig: bash('echo a') } }), cluster('b', { credentials: { kubeconfig: bash('echo a') }, tunnel: tunnel() })] }),
  // A target that holds both a path and a source is known by its path.
  forwards({ kubernetes: [cluster('r', { kubeconfig: '/k/a' })] }, { kubernetes: [{ name: 'lab', kubeconfig: '/k/a', credentials: { kubeconfig: secret('K') }, proxyPort: 8001 }] }),
  forwards({ kubernetes: [cluster('r', { credentials: { kubeconfig: secret('K') } })] }, { kubernetes: [{ name: 'lab', kubeconfig: '/k/a', credentials: { kubeconfig: secret('K') }, proxyPort: 8001 }] }),
  // An empty list of options and none at all, behind one server.
  { postgres: [behind('a', { options: [] }), behind('b', {})] },
  { postgres: [behind('a', {}), behind('b', { options: [] })] },
  forwards({ ssh: [server('f', { options: [] }), server('g', {})] }),
  // The warnings of the old fields of a new server and of a new cluster.
  forwards({ ssh: [server('f', { passwordEnv: 'P', identityFile: '/k' })], kubernetes: [cluster('r', { kubeconfig: '/k', tunnel: tunnel({ passwordEnv: 'Q', identityFile: '/k/t' }) })] }),
];
