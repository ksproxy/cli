// Inventory files with one change (sometimes two): a key twice, a wrong type, an unknown field, odd numbers, deep
// nesting, a cut end. From the valid recorded ones and from the rich files below. make.mjs uses it.

const S = (key) => ({ from: 'secret', key });
const full = {
  secrets: { PG_PASSWORD: { command: ['pass', 'show', 'pg'] } },
  reviewers: {
    main: { baseUrl: 'https://llm.example.com/v1', model: 'small-1', credentials: { apiKey: S('REVIEW_KEY') }, timeoutSeconds: 5, maxCalls: 9 },
    second: { baseUrl: 'http://127.0.0.1:8080', model: 'm', keyEnv: 'OLD_KEY' },
  },
  extraCaFiles: ['~/certs/a.pem', '/etc/ssl/b.pem'],
  kinds: {
    shop: { program: 'shopctl', label: 'sh', description: 'the shop', args: ['--region', 'eu'], ping: 'status', pingEvery: 60 },
    dns: { program: '/usr/bin/dig' },
  },
  portforwards: {
    ssh: [
      { name: 'via-web', target: 'web1', to: '192.0.2.30:6379' },
      { name: 'new-srv', to: 'db1.example.com:5432', host: 'bastion1', jumps: ['ssh ops@192.0.2.10'], localPort: 15432 },
      {
        name: 'keyed', to: '[2001:db8::5]:3306', host: 'bastion2', options: ['Port=2222', 'UserKnownHostsFile=/k/kh'],
        credentials: { identityFile: { from: 'file', key: '~/.ssh/b2' }, password: S('BASTION2_PW') }, description: 'kept',
      },
    ],
    kubernetes: [
      { name: 'k8s-pg', target: 'lab', to: 'postgres.billing.svc:5432' },
      {
        name: 'reports', to: 'reports.reports.svc:8080', kubeconfig: '/k/reports.yaml', localPort: 18080,
        tunnel: { host: 'bastion3', localPort: 16443, remote: '127.0.0.1:6443', identityFile: '/k/t', options: ['UserKnownHostsFile=/k/th'], passwordEnv: 'HOP_PW' },
      },
      {
        name: 'reports-ui', to: 'web-0.ui.reports.svc.cluster.local:80', credentials: { kubeconfig: S('LAB_KUBE') },
        tunnel: { host: 'bastion4', localPort: 16444, remote: 'api:6443', credentials: { identityFile: S('HOP_KEY') } },
      },
    ],
  },
  targets: {
    shop: [{ name: 'shop-eu', args: ['--json'], env: { SHOP_TOKEN: S('SHOP_TOKEN'), OLD: { fromEnv: 'SHOP_OLD' } }, allow: ['orders list'] }],
    oracle: [{ name: 'erp', service: 'ERPPDB1', user: 'agent_ro', passwordEnv: 'ERP_PW', portforward: 'new-srv', allow: ['select 1 from dual'] }],
    mssql: [{ name: 'sales', host: 'sales.example.com', database: 'sales', user: 'agent_ro', passwordEnv: 'SALES_PW', allow: ['select 1'] }],
    cassandra: [{ name: 'events-db', keyspace: 'events', user: 'agent_ro', passwordEnv: 'EVENTS_PW', portforward: 'new-srv', allow: ['select * from t'] }],
    ssh: [
      { name: 'web1', host: 'deploy@web1.example.com', description: 'web', allow: ['uptime'], block: ['rm ...'], maxOutputKiB: 512 },
      { name: 'web2', host: 'web2', jumps: ['ssh -p 2222 ops@j1'], identityFile: '~/.ssh/w2', passwordEnv: 'WEB2_PW', allow: ['df -h'], fileRoots: ['/srv', '~/logs'] },
    ],
    kubernetes: [
      { name: 'lab', kubeconfig: '~/.kube/lab.yaml', proxyPort: 8001, allow: ['get pods'], tunnel: { host: 'bastion1', localPort: 16445, remote: '127.0.0.1:6443' } },
    ],
    local: [{ name: 'infra', cwd: '~/projects/infra', allow: ['git status'], review: { reviewer: 'main', programs: ['git'], policy: 'read only' } }],
    http: [
      { name: 'grafana', baseUrl: 'https://grafana.example.com', auth: { bearerEnv: 'GRAFANA_TOKEN' }, allow: ['GET /api/search'], tunnel: { host: 'bastion1', jumps: ['ssh ops@192.0.2.10'] } },
      { name: 'ui', baseUrl: 'https://db1.example.com:5432', allow: ['GET /'], portforward: 'new-srv' },
      { name: 'api', baseUrl: 'https://api.example.com', credentials: { token: S('API_TOKEN'), headers: { 'X-Org': { from: 'env', key: 'ORG' } } }, allow: ['GET /v1/*'] },
    ],
    command: [{ name: 'report', program: '/usr/local/bin/report', env: { TOKEN: S('REPORT_TOKEN') }, allow: ['--format text'] }],
    redis: [{ name: 'cache', portforward: 'via-web', allow: ['get *'] }],
    postgres: [
      { name: 'billing', database: 'billing', user: 'ro', passwordEnv: 'PG_PASSWORD', portforward: 'k8s-pg', allow: ['select 1'] },
      { name: 'orders', credentials: { uri: S('ORDERS_URI') }, tunnel: { host: 'bastion5', credentials: { password: S('HOP5_PW') } }, allow: ['select 1'] },
      { name: 'stock', host: 'db2.example.com', database: 'stock', userEnv: 'STOCK_USER', passwordEnv: 'STOCK_PW', allow: ['select 1'], review: { reviewer: 'second', policy: 'reads' } },
    ],
    mongodb: [{ name: 'docs', uriEnv: 'DOCS_URI', database: 'docs', allow: ['db.items.find({})'], portforward: 'keyed' }],
    kafka: [{ name: 'events', bootstrap: 'k1.example.com:9093', credentials: { clientConfig: { from: 'file', key: '~/k.properties' } }, allow: ['topics --list'] }],
    mcp: [{ name: 'tracker', command: ['uvx', 'some-server@1.0'], env: { URL: 'https://jira.example.com', TOKEN: S('MCP_TOKEN') }, allow: ['get_issue', { tool: 'add_comment', arguments: { key: 'regex(A-[0-9]+)' } }] }],
  },
};

// The same file in the older form: the kinds at the top level.
const { targets, ...settings } = full;
export const RICH = [full, { ...settings, ...targets }].map((value) => JSON.stringify(value, null, 1));

const VOCABULARY = [
  'name', 'description', 'allow', 'block', 'review', 'init', 'manifestRoots', 'proxyPort', 'fileRoots', 'maxOutputKiB', 'host', 'port',
  'identityFile', 'options', 'jumps', 'passwordEnv', 'credentials', 'tunnel', 'portforward', 'portforwards', 'targets', 'ssh', 'kubernetes',
  'local', 'http', 'command', 'redis', 'postgres', 'mongodb', 'sqlite', 'reviewers', 'secrets', 'extraCaFiles', 'to', 'localPort', 'target',
  'kubeconfig', 'uriEnv', 'userEnv', 'user', 'database', 'baseUrl', 'model', 'keyEnv', 'timeoutSeconds', 'maxCalls', 'from', 'key', 'args',
  'remote', 'uri', 'password', 'token', 'apiKey', 'headers', 'env', 'auth', 'clientConfig', 'cwd', 'url', 'tls',
  'kinds', 'shop', 'dns', 'program', 'ping', 'pingEvery', 'label', 'oracle', 'cassandra', 'mssql', 'service', 'keyspace',
  '__proto__', 'constructor', 'toString', '1', '10', '', 'Name', 'na me', 'é', '\u{1F600}', 'x'.repeat(80),
];
// JSON as it is written in the file.
const ODD = [
  'null', 'true', 'false', '0', '-0', '1', '1.0', '1.5', '1e3', '1E+2', '1e400', '-1', '1023', '1024', '3000', '65535', '65536', '4097',
  '255', '256', '4096', '4294967297', '9007199254740993', '0.1e1', '100000', '100001', '60', '61',
  '""', '" "', '"x"', '"-x"', '"a b"', '"~"', '"~/x"', '"~root/x"', '"/abs/y"', '"rel"', '"PATH"', '"KSPROXY_X"', '"SECRET_A"',
  '"LC_ALL"', '"_"', '"A"', '"any"', '"web1"', '"lab"', '"bastion1"', '"db1.example.com:5432"', '"[2001:db8::1]:22"',
  '"a.b.svc:1"', '"ssh u@j"', '"ssh  -i ~/k  u@j"', '"UserKnownHostsFile=~/h"', '"StrictHostKeyChecking=no"', '"ProxyCommand=x"',
  '"/dev/null"', '"secret X"', '"file (identityFile)"', '"é"', '"\\u0000"', '"\\n"', '"a\\\\*"', '"\\ud800"', '"\\ud83d\\ude00"',
  '"KSREF_1"', '"/KSREF_2"', '"regex(a+)"', '"a ... *"', '"-"', '"*"',
  '[]', '{}', '["a"]', '[null]', '[1]', '["/a","/a/"]', '["~/x","/x"]', '["a","a"]', '["Port=1","Port=2"]',
  '{"from":"secret","key":"K"}', '{"from":"env","key":"K"}', '{"from":"bash","args":"echo 1"}', '{"from":"file","key":"~/.k"}',
  '{"from":"secret","key":"K","x":1}', '{"from":"secret"}', '{"reviewer":"main"}', '{"host":"bastion1"}', '{"command":["true"]}',
  '{"identityFile":{"from":"file","key":"/k"}}', '{"password":{"from":"secret","key":"P"}}', '{"ssh":[]}', '{"ssh":[{"name":"z","host":"z"}]}',
];
const AFFIX = [' ', '-', '/', '*', '\\', '.', 'é', '\u0001', '~/', '..', ':', '0', 'A', '_', '\u00a0', '\ufeff', '\u2028'];

// The parts of addresses, so that each way of `new URL` to read, change or refuse one comes up.
const SCHEMES = ['https://', 'http://', 'HTTPS://', 'Http://', 'https:', 'https:/', 'https:///', 'http:\\\\', 'ftp://', 'ws://', 'wss://', 'file://', 'mongodb://', 'mailto:', 'x-y+z.1://', '//', '', ' https://', '\thttps://', 'ht\ntps://'];
const USERS = ['', '', '', 'u@', 'u:p@', ':@', '@', 'a%40b:c@', 'u:p@@', 'é:ü@', 'u @'];
const HOSTS = ['llm.example.com', 'API.Example.COM', 'localhost', 'LOCALHOST', '127.0.0.1', '127.1', '0x7f.0.0.1', '0177.0.0.1', '2130706433', '999.1.1.1', '1.2.3.4.5', '1.2.3.09',
  '[::1]', '[0:0::0:1]', '[::ffff:192.0.2.1]', '[::g]', '[::1', 'é.example', 'bücher.example', 'ＥＸＡＭＰＬＥ.com', 'xn--bcher-kva.example', 'xn--', 'xn--a', 'a%41.example', '%zz.example', '%e2%80%8b',
  'a..example', 'example.com.', '.', '', 'a b', 'a<b', 'a^b', 'a|b', 'a_b', 'a-.example', 'x'.repeat(70), '0', '１２７.0.0.1', 'ß.example', 'a\u00ad.example', 'a\u200d.example', 'a\ud83d\ude00.example'];
const ADDRESS_PORTS = ['', '', '', ':443', ':80', ':8080', ':0', ':65535', ':65536', ':', ':abc', ':-1', ':0443', ':99999999999999999999'];
const PATHS = ['', '/', '/v1', '/v1/', '//v1', '/a/../b', '/a/%2e%2E/b', '/a/./', '/..', '\\v1', '/a b', '/é', '/%', '/%zz', '/"<>`{}', "/'", '/C:/x', '/C|/x'];
const TAILS = ['', '', '', '?', '#', '?q=1', '?api_key=abc', '?a b#c d', "?'\"<>", '#"<>`', ' ', '\t', '\n', '\u0000', '\u00a0', '\ufeff', '\u2028'];
const ADDRESS_KEYS = ['baseUrl', 'url', 'to', 'remote', 'host', 'bootstrap'];

export function mutations(valid, seed) {
  let state = (seed % 2147483646) + 1;
  const next = (n) => {
    state = (state * 48271) % 2147483647;
    return state % n;
  };
  const pick = (list) => list[next(list.length)];

  // A tree that can hold a key twice and any text of a number.
  const tree = (value) => {
    if (Array.isArray(value)) return { a: value.map(tree) };
    if (value !== null && typeof value === 'object') return { o: Object.keys(value).map((k) => [k, tree(value[k])]) };
    return { s: JSON.stringify(value) };
  };
  const write = (node, pretty, indent = '') => {
    if (node.s !== undefined) return node.s;
    const [open, close, parts] = node.a
      ? ['[', ']', node.a.map((child) => write(child, pretty, `${indent} `))]
      : ['{', '}', node.o.map(([key, child]) => `${JSON.stringify(key)}:${pretty ? ' ' : ''}${write(child, pretty, `${indent} `)}`)];
    if (!pretty || parts.length === 0) return `${open}${parts.join(',')}${close}`;
    return `${open}\n${parts.map((part) => `${indent} ${part}`).join(',\n')}\n${indent}${close}`;
  };
  // Every node with the list it stands in, so that it can be replaced or removed.
  const places = (root) => {
    const out = [];
    const walk = (node, parent, index, depth) => {
      out.push({ node, parent, index, depth });
      (node.a ?? []).forEach((child, i) => walk(child, node, i, depth + 1));
      (node.o ?? []).forEach(([, child], i) => walk(child, node, i, depth + 1));
    };
    walk(root, null, 0, 0);
    return out;
  };
  const put = ({ parent, index }, node) => {
    if (parent.a) parent.a[index] = node;
    else parent.o[index][1] = node;
  };
  const copy = (node) => structuredClone(node);
  const odd = () => ({ s: pick(ODD) });

  const change = (root) => {
    const all = places(root);
    const inner = all.slice(1);
    const objects = all.filter((p) => p.node.o);
    const lists = all.filter((p) => p.node.a && p.node.a.length > 0);
    const where = pick(inner.length > 0 ? inner : all);
    const object = pick(objects);
    switch (next(14)) {
      case 0: case 1: case 2: if (where.parent) put(where, odd()); break;
      case 3: if (where.parent) (where.parent.a ?? where.parent.o).splice(where.index, 1); break;
      case 4: case 5: if (object) object.node.o.splice(next(object.node.o.length + 1), 0, [pick(VOCABULARY), next(3) === 0 && inner.length > 0 ? copy(pick(inner).node) : odd()]); break;
      case 6: {
        if (!object || object.node.o.length === 0) break;
        const [key, value] = pick(object.node.o);
        object.node.o.splice(next(object.node.o.length + 1), 0, [key, next(2) === 0 ? copy(value) : odd()]);
        break;
      }
      // The value of another place: another name, port or path, so that two entries name one.
      case 7: if (where.parent) put(where, copy(pick(all.filter((p) => p.depth === where.depth)).node)); break;
      case 8: if (object && object.node.o.length > 0) pick(object.node.o)[0] = pick(VOCABULARY); break;
      case 9: {
        if (lists.length === 0) break;
        const list = pick(lists).node.a;
        const made = copy(pick(list));
        if (made.o && next(2) === 0) {
          for (const member of made.o) if (member[0] === 'name') member[1] = { s: JSON.stringify(`n${next(9)}`) };
        }
        list.splice(next(list.length + 1), 0, made);
        break;
      }
      case 10: {
        const from = pick(objects.filter((p) => p.node.o.length > 0));
        if (!from) break;
        const [member] = from.node.o.splice(next(from.node.o.length), 1);
        const to = pick(places(root).filter((p) => p.node.o));
        (to ?? from).node.o.push(member);
        break;
      }
      case 11: {
        if (!where.parent) break;
        let node = where.node;
        const depth = next(2) === 0 ? 1 + next(3) : 60 + next(120);
        const list = next(2) === 0;
        for (let i = 0; i < depth; i += 1) node = list ? { a: [node] } : { o: [['x', node]] };
        put(where, node);
        break;
      }
      default: {
        const strings = all.filter((p) => p.parent && p.node.s?.startsWith('"'));
        if (strings.length === 0) break;
        const at = pick(strings);
        let value = JSON.parse(at.node.s);
        const sign = pick(AFFIX);
        const kind = next(4);
        if (kind === 0) value = sign + value;
        else if (kind === 1) value += sign;
        else if (kind === 2) value = value.toUpperCase();
        else value = value.slice(0, next(value.length + 1)) + sign + value.slice(next(value.length + 1));
        put(at, { s: JSON.stringify(value) });
      }
    }
  };

  const address = () => {
    const made = `${pick(SCHEMES)}${pick(USERS)}${pick(HOSTS)}${pick(ADDRESS_PORTS)}${pick(PATHS)}${pick(TAILS)}`;
    if (next(10) !== 0) return made;
    const at = next(made.length + 1);
    return `${made.slice(0, at)}${pick([' ', '\\', '%', '#', '?', '@', ':', '[', ']', '/', '.', '\t', '\u0001', 'é'])}${made.slice(at)}`;
  };
  // A random address in the fields that take one: in each with the chance of 1 in `rare`, in one at least.
  const addresses = (root, rare) => {
    const members = places(root).flatMap((p) => p.node.o ?? []).filter(([key, node]) => ADDRESS_KEYS.includes(key) && node.s !== undefined);
    if (members.length === 0) return;
    const chosen = members.filter(() => next(rare) === 0);
    for (const member of chosen.length > 0 ? chosen : [pick(members)]) member[1] = { s: JSON.stringify(address()) };
  };

  const bases = valid.map((text) => tree(JSON.parse(text)));
  const rich = RICH.map((text) => tree(JSON.parse(text)));
  // Files with reviewers alone, so that nearly every case comes to their addresses.
  const reviewed = () => ({ o: [['reviewers', { o: Array.from({ length: 1 + next(3) }, (_, i) => [`r${i}`, tree({ baseUrl: address(), model: 'm' })]) }]] });
  return () => {
    const kind = next(8);
    if (kind === 0) return write(reviewed(), false);
    const root = copy(next(5) < 3 || bases.length === 0 ? pick(rich) : pick(bases));
    if (kind < 3) addresses(root, pick([1, 3, 6]));
    if (kind !== 1) change(root);
    if (next(8) === 0) change(root);
    let text = write(root, next(3) === 0);
    const cut = next(40);
    if (cut === 0) text = text.slice(0, next(text.length + 1));
    else if (cut === 1) {
      const at = next(text.length + 1);
      text = text.slice(0, at) + pick([',', ']', '}', '"', '\\', '*', '\\*', '\u0000', '\ufeff', '//', ' ', ':', '{', '[', 'x', '1']) + text.slice(at);
    } else if (cut === 2) {
      const at = next(text.length);
      text = text.slice(0, at) + text.slice(at + 1);
    } else if (cut === 3) text = `\ufeff${text}`;
    else if (cut === 4) text = `${text}\n${text.slice(0, next(30))}`;
    return text;
  };
}
