import path from 'node:path';
import {
  allowWarnings, decideNamed, describeAllow, fieldWarnings, markedWith, matchNamed, ruleSample,
} from '../../rules/allowlist.js';
import { argsPlaces } from '../../rules/spans.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import {
  InventoryError, absolutePath, checkAllow, checkBlock, checkHost, checkIdentityFile, checkKeys, checkPort, checkReview, isObject,
} from '../../inventory/checks.js';
import { minimalEnv } from '../../server/exec.js';
import { kubectlBin, socketPath } from '../../inventory/paths.js';
import { isSecretRef } from '../../secrets/secret-file.js';
import { checkSshOptions, knownHostsFiles } from '../ssh/master.js';
import { checkPasswordEnv } from '../ssh/index.js';
import { keyAloneText, notNeeded } from '../ssh/password-login.js';
import { sessionProtected } from '../local/folder.js';
import {
  READ_VERBS, argsRefusal, blockRuleWarnings, closeCluster, hardRefusalDetail, killProxy, kubeReach, kubeconfigText, kubectlArgs, lockWarnings, openCluster, portListening,
  reapStaleProxies, versionCheck,
} from './cluster.js';
import { REVIEWED } from '../shared.js';
import { ICONS } from '../icons.js';
import { sayText } from '../../texts/say.js';
import { BRACES } from '../../texts/values.js';

const REMOTE_RE = /^[A-Za-z0-9.-]+:\d{1,5}$/;
// The fields of the connection to a cluster: a kubernetes target has them, and so has a new cluster of a port forward
// (src/ports/portforward.js). kubeConnection checks them for both.
export const KUBE_CONNECTION_KEYS = Object.freeze(['kubeconfig', 'tunnel', 'credentials']);
// Every key of a kubernetes target.
export const KUBE_KEYS = Object.freeze(['name', 'kubeconfig', 'proxyPort', 'tunnel', 'manifestRoots', 'description', 'allow', 'block', 'review', 'credentials']);
const TUNNEL_KEYS = ['host', 'localPort', 'remote', 'identityFile', 'options', 'passwordEnv'];

function downMessage(target, state) {
  if (state === 'auth') return 'token rejected by the cluster';
  if (state === 'fail') return `cluster did not answer, see kube-${target.name}.log`;
  return 'proxy is not answering';
}

const SAMPLE = [
  {
    name: 'lab',
    kubeconfig: '~/.kube/lab-agent.yaml',
    proxyPort: 8001,
    tunnel: { host: 'bastion.example.com', localPort: 16443, remote: '127.0.0.1:6443' },
    manifestRoots: ['~/projects/lab/manifests'],
    description: 'lab cluster',
    allow: ['get ...', 'describe ...', 'logs ...', 'rollout status ...', 'apply -f *'],
  },
];

// The kubeconfig of an entry, expanded. One that was not written at all is asked for by its key of credentials.
export function checkKubeconfigPath(value, where) {
  if (value === undefined) throw new InventoryError(sayText('valKubeconfigNeeded', { where, ...BRACES }));
  return absolutePath(value, `${where}: kubeconfig`);
}

// The connection to a cluster, the fields of KUBE_CONNECTION_KEYS of an entry: a kubernetes target, or a new cluster of
// a port forward, which both call it, so that each field has the same check and the same message in both. The port of the
// tunnel is checked with seenPorts, as every port of the file. Gives { kubeconfig, tunnel }: kubeconfig with "~/"
// expanded, tunnel null or { host, localPort, remote }, with identityFile, options and passwordEnv (the saved password
// of the login of its ssh, checked as the one of an ssh target) only when they are given.
export function kubeConnection(entry, where, seenPorts) {
  const kubeconfig = checkKubeconfigPath(entry.kubeconfig, where);
  if (entry.tunnel === undefined) return { kubeconfig, tunnel: null };
  if (!isObject(entry.tunnel)) throw new InventoryError(sayText('invMustObject', { where: `${where}: tunnel` }));
  checkKeys(entry.tunnel, TUNNEL_KEYS, `${where}: tunnel`);
  checkHost(entry.tunnel.host, `${where}: tunnel.host`);
  checkPort(entry.tunnel.localPort, `${where}: tunnel.localPort`, seenPorts);
  const remotePort = typeof entry.tunnel.remote === 'string' ? Number(entry.tunnel.remote.split(':').pop()) : NaN;
  if (typeof entry.tunnel.remote !== 'string' || !REMOTE_RE.test(entry.tunnel.remote)
    || remotePort < 1 || remotePort > 65535) {
    throw new InventoryError(sayText('valRemote', { where }));
  }
  const identityFile = checkIdentityFile(entry.tunnel.identityFile, `${where}: tunnel.identityFile`);
  const options = checkSshOptions(entry.tunnel.options, `${where}: tunnel.options`);
  const passwordEnv = checkPasswordEnv(entry.tunnel.passwordEnv, `${where}: tunnel.passwordEnv`, options);
  return {
    kubeconfig,
    tunnel: {
      host: entry.tunnel.host,
      localPort: entry.tunnel.localPort,
      remote: entry.tunnel.remote,
      ...(identityFile === undefined ? {} : { identityFile }),
      ...(options.length === 0 ? {} : { options }),
      ...(passwordEnv === undefined ? {} : { passwordEnv }),
    },
  };
}

// The fields that a target with fileRoots adds to its session record: fileRoots, the files that ksproxy protects, and
// protectedProblem when they could not all be known. None for a target without the key.
function filesOf(target, secretFiles, env, unknown) {
  if (target.fileRoots === undefined) return {};
  return {
    fileRoots: target.fileRoots,
    protected: sessionProtected(secretFiles, env),
    ...(unknown ? { protectedProblem: true } : {}),
  };
}

// The first port from port upward that used does not hold; it is added to used, so the next call skips it.
function nextFree(port, used) {
  let next = port;
  while (used.has(next)) next += 1;
  used.add(next);
  return next;
}

// The rules, each with the gate for the words it names, with the manifestRoots and the fileRoots of the target and the
// protected files that a session or ksproxy check gave it. Arguments that are not a list of words never reach a rule.
// A refusal of no rule (unmatched) keeps the arguments, for the reviewer. The block list comes right after the shape of the
// arguments: a call that a block rule matches is refused whatever the rules and the gate say.
function decideKube(target, args, env = process.env) {
  const shape = argsRefusal(args);
  if (shape !== null) return markedWith({ allowed: false, ...shape }, () => ({ by: 'reader', at: null, marks: [] }));
  const blocked = blockRefusal(args, target.block);
  if (blocked !== null) return blocked;
  const options = {
    fileRoots: target.fileRoots ?? [], protectedList: target.protected, protectedProblem: target.protectedProblem === true, env,
  };
  const reach = kubeReach(env);
  const check = (words, named, rule) => hardRefusalDetail(words, target.manifestRoots ?? [], {
    ...options, named, rule, reach,
  });
  const decision = decideNamed(args, target.allow, check);
  return decision.unmatched === true ? { ...decision, argv: [...args] } : decision;
}

// The word rules that can never allow anything: the gate refuses the simplest command of the rule, with what the rule
// names, by a refusal that no rule lifts (config, a flag of CLOSED_FLAGS, a combined word that may hold -f, a "--"
// after a flag, the verb not first). allow[N]: this rule never allows anything: the reason. Only word rules come here
// (ruleSample gives null for a regex rule), and a word rule has one way of matching, so matchNamed alone gives what
// decideNamed would try.
function neverWarnings(target) {
  if (!Array.isArray(target.allow)) return [];
  return target.allow.flatMap((rule, i) => {
    const words = ruleSample(rule);
    if (words === null || words.length === 0) return [];
    const refusal = hardRefusalDetail(words, target.manifestRoots ?? [], { fileRoots: target.fileRoots ?? [], named: matchNamed(words, rule), rule });
    return refusal?.never === true ? [`allow[${i}]: this rule never allows anything: ${refusal.reason}`] : [];
  });
}

// The warnings of the rules: a slow block rule first, then a block rule that can only match a call that the gate refuses; then a slow pattern, a word rule that a missing field of the target
// stops (judged without the block list), a word rule that can never allow anything, and a regex rule that writes a word
// that the proxy guards but does not open its path (a rule that a block rule makes dead opens nothing, and gets none);
// last, each allow rule that a block rule makes dead.
function ruleWarnings(target) {
  const block = blockWarnings(target.allow, target.block);
  const slow = (warning) => warning.startsWith('block[');
  return [
    ...block.filter(slow),
    ...blockRuleWarnings(target.block),
    ...allowWarnings(target.allow),
    ...fieldWarnings(target.allow, (words, rule) => decideKube({ ...target, block: [], allow: [rule] }, words)),
    ...neverWarnings(target),
    ...lockWarnings(target.allow, target.block),
    ...block.filter((warning) => !slow(warning)),
  ];
}

export default {
  key: 'kubernetes',
  flag: 'kube',
  label: 'kube',
  glyph: ICONS.kube,
  word: 'kube',
  noun: 'cluster',
  countNoun: 'cluster',
  sample: SAMPLE,
  // The sample with its proxy port, then its tunnel port, moved up to the first port that taken does not hold.
  freeSample(taken) {
    const used = new Set(taken);
    return SAMPLE.map((entry) => ({
      ...entry,
      proxyPort: nextFree(entry.proxyPort, used),
      tunnel: { ...entry.tunnel, localPort: nextFree(entry.tunnel.localPort, used) },
    }));
  },
  validate(entry, where, { reviewers, seenPorts }) {
    checkKeys(entry, KUBE_KEYS, where);
    // The proxy port first, so that a tunnel port that is the same is refused at the tunnel.
    checkPort(entry.proxyPort, `${where}: proxyPort`, seenPorts);
    const { kubeconfig, tunnel } = kubeConnection(entry, where, seenPorts);

    let manifestRoots = [];
    if (entry.manifestRoots !== undefined) {
      if (!Array.isArray(entry.manifestRoots)) throw new InventoryError(sayText('valArray', { where, field: 'manifestRoots' }));
      manifestRoots = entry.manifestRoots.map((root, j) => absolutePath(root, `${where}: manifestRoots[${j}]`));
    }

    const allow = checkAllow(entry, where);
    const block = checkBlock(entry, where);
    return {
      kind: 'kubernetes',
      name: entry.name,
      kubeconfig,
      proxyPort: entry.proxyPort,
      tunnel,
      manifestRoots,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  // A kubeconfig and a key file of the tunnel from a source (src/secrets/credentials.js), and the saved password of the login of
  // its tunnel (tunnel.passwordEnv): each value is looked up and, but a file, asked for by start as any other secret. A
  // password goes only to the ssh of that tunnel, never to kubectl. With an
  // identityFile too, a reconnect, or a start that cannot ask, may go without it (optionalAtReconnect), as for an ssh target.
  secrets(target) {
    const files = [target.kubeconfig, target.tunnel?.identityFile].filter(isSecretRef);
    const name = target.tunnel?.passwordEnv;
    if (name === undefined) return { env: files, files: [] };
    return { env: [...files, name], files: [], ...(target.tunnel.identityFile === undefined ? {} : { optionalAtReconnect: [name] }) };
  },
  // The way of the login of its tunnel with a saved password, for the memory of start: the tunnel, named by the
  // target, or null without the field.
  passwordWay(target) {
    return target.tunnel?.passwordEnv === undefined ? null : { ...target.tunnel, name: target.name };
  },
  // The kubeconfig of every entry, and the key file and the known hosts files of its tunnel when it names them. The
  // entries of another inventory file come here as they are written; otherSecretFiles keeps the texts that are paths.
  secretFiles(targets) {
    return targets.flatMap((k) => [k.kubeconfig, k.tunnel?.identityFile, ...knownHostsFiles(k.tunnel?.options)])
      .filter((file) => typeof file === 'string');
  },
  // The ports on this machine that the entries listen on: the proxy port and the tunnel port of each. The entries are
  // validated targets, the entries of another inventory file read as JSON, or the targets of a session file.
  ports(entries) {
    return entries.flatMap((entry) => [entry.proxyPort, entry.tunnel?.localPort]);
  },
  // Stops the proxies a killed run left, by their pid files.
  async reapStale({ socketDir }) {
    const reaped = await reapStaleProxies(socketDir);
    return reaped > 0 ? [`closed ${reaped} proxy process(es) left by an earlier run`] : [];
  },
  // Only checks the length of the tunnel socket path; openCluster builds it again.
  prepare(targets, { env }) {
    for (const t of targets) {
      if (t.tunnel) socketPath('tun', t.name, env);
    }
    return new Map();
  },
  // The open of a target with a tunnel starts an ssh that can ask its own question on the terminal: start shows the
  // OPENING line of the target at once, before it.
  sshMayAsk(t) {
    return t.tunnel !== null && t.tunnel !== undefined;
  },
  openingMessage(t) {
    return `port ${t.proxyPort}`;
  },
  // secretFilesProblem is set when another inventory file could not be read: record then marks the protected files of
  // a target with fileRoots as unknown, so that --from-file is refused.
  // A tunnel with passwordEnv (ctx.askpass, the helper of the project; the value in ctx.secrets): its ssh logs in through
  // one login of the helper, as an ssh target (savedPasswordLogin), with the stop signal; at a reconnect it cannot ask
  // any other question. A login that the server may have refused fails with gaveSecret; one that never asked for the
  // value opens with a WARN and unusedSecrets. At a reconnect, or at a start that cannot ask, a tunnel with an identityFile
  // whose value was not found (ctx.missingSecrets) opens with the key alone, as without the field.
  async open(t, {
    sessionDir, env, signal, reconnect, secretFilesProblem, inScreen, askpass, secrets, missingSecrets, privateFiles,
  }) {
    // A kubeconfig and a key from a source are written to private files, the kubeconfig checked first, for kubectl proxy
    // and the ssh of the tunnel; start removes them with the target.
    let { kubeconfig } = t;
    let { tunnel } = t;
    if (isSecretRef(kubeconfig)) {
      const made = await privateFiles.place({
        target: t.name, key: 'kubeconfig', value: kubeconfig, secrets, signal,
      });
      if (made.error !== undefined) return { ok: false, error: made.error };
      kubeconfig = made.path;
    }
    if (isSecretRef(tunnel?.identityFile)) {
      const made = privateFiles.place({
        target: t.name, key: 'tunnel.identityFile', value: tunnel.identityFile, secrets,
      });
      if (made.error !== undefined) return { ok: false, error: made.error };
      tunnel = { ...tunnel, identityFile: made.path };
    }
    const name = t.tunnel?.passwordEnv;
    const missing = missingSecrets?.[name];
    const saved = name !== undefined && askpass !== undefined && missing === undefined;
    // At a reconnect the stop signal of the open goes to the ssh of its tunnel, which cannot ask a question, as for an
    // ssh target. In the screen of start --interactive (inScreen) the proxy runs in a process group of its own, and the stop
    // signal ends it while open waits for it (stop). In ksproxy start it runs as before, with the terminal.
    const password = saved ? {
      askpass, way: { ...t.tunnel, name: t.name }, value: secrets[name], reconnect: reconnect === true,
    } : undefined;
    const r = await openCluster({ ...t, kubeconfig, tunnel }, {
      sessionDir,
      hide: privateFiles?.hide,
      ...(inScreen === true ? { group: true, stop: signal } : {}),
      ...((reconnect === true || missing !== undefined) && !saved ? { signal, batch: true } : {}),
      ...(saved ? { signal, password } : {}),
    }, env);
    if (!r.ok && missing !== undefined) return { ok: false, error: keyAloneText(r.error, missing) };
    if (!r.ok) return r;
    const extras = secretFilesProblem ? { handle: r, secretFilesProblem: true } : { handle: r };
    const unused = r.unusedSecrets === undefined ? {} : { notes: [notNeeded(name)], unusedSecrets: r.unusedSecrets };
    return {
      ok: true, extras, ...(r.state === 'up' ? {} : { warn: downMessage(t, r.state) }), ...unused,
    };
  },
  // The check of ksproxy doctor: GET /version through the proxy that open started.
  doctor(opened, { timeoutMs, signal }) {
    return versionCheck(opened.target.proxyPort, { timeoutMs, signal });
  },
  closeLimit: 'kubeCloseMs',
  closeMs: 20000,
  close(o, { env }) {
    return closeCluster(o.handle, env);
  },
  onCloseTimeout(o) {
    killProxy(o.handle);
  },
  // A target with fileRoots also keeps the files that ksproxy protects, as a local target does, and whether they were
  // unknown; a target without the key is recorded as before.
  record(o, { env, secretFiles, reviewed }) {
    return {
      kind: 'kubernetes',
      name: o.target.name,
      description: o.target.description,
      allow: o.target.allow,
      ...(o.target.block?.length > 0 ? { block: o.target.block } : {}),
      proxyPort: o.target.proxyPort,
      manifestRoots: o.target.manifestRoots,
      ...filesOf(o.target, secretFiles, env, o.secretFilesProblem === true),
      tunnel: o.handle.tunnel,
      state: o.handle.state,
      ...(reviewed ? { review: true } : {}),
    };
  },
  sessionFiles(opened) {
    return [{
      name: 'kubeconfig',
      text: kubeconfigText(opened.map((o) => ({ name: o.target.name, proxyPort: o.target.proxyPort }))),
    }];
  },
  downMessage,
  backMessage: 'connection is back',
  decide: decideKube,
  wordPlaces: argsPlaces,
  ruleWarnings,
  // ksproxy check has no session: a target with fileRoots gets what record gives it. It never refuses: when another
  // inventory file cannot be read, only --from-file is refused.
  forCheck(target, { env, secretFiles, secretFilesProblem }) {
    return { target: { ...target, ...filesOf(target, secretFiles, env, Boolean(secretFilesProblem)) } };
  },
  notForReview(argv) {
    if (!READ_VERBS.has(argv[0])) return `only read verbs are reviewed, and ${argv[0]} is not one`;
    return null;
  },
  command(target, decision, { dir, env, input }) {
    return {
      program: kubectlBin(env),
      args: kubectlArgs(path.join(dir, 'kubeconfig'), target.name, decision.argv ?? input),
      options: {
        env: minimalEnv(env, {
          KUBECONFIG: path.join(dir, 'kubeconfig'), KUBERC: 'off', KUBECTL_KUBERC: 'false',
        }),
      },
    };
  },
  async state(target) {
    if (!(await portListening(target.proxyPort))) return 'down';
    return target.state;
  },
  scrubText(text, targets) {
    let out = text;
    for (const target of targets) {
      if (!Number.isInteger(target.proxyPort)) continue;
      out = out.replace(new RegExp(`(?:127\\.0\\.0\\.1|localhost):${target.proxyPort}(?!\\d)`, 'g'), '<proxy>');
    }
    return out;
  },
  toolBullet: '- `kubectl { cluster, args, timeout_seconds? }` - run kubectl against a cluster.',
  cutHint: 'logs --tail=200 or --since=10m, -l to select, -o name',
  agentSection(target) {
    const lines = [
      `### Kubernetes cluster \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`kubectl\` with \`cluster: "${target.name}"\``,
      `- Allowed commands: ${describeAllow(target.allow)}`,
      ...(target.block?.length > 0 ? [`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`] : []),
      '- Pass `args` as an array with the verb first, one element per argument, for example `["get","pods","-n","web"]`.',
      '- Write short flags separately (`-o json`, not `-ojson`).',
      '- kubectl takes the verb first and only a fixed set of flags; any other verb or flag is refused unless a rule of this cluster writes it; no rule opens `config`, `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` or `--proxy-url`. Output formats are `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`.',
    ];
    if (target.manifestRoots.length > 0) {
      lines.push(`- \`-f\` and \`--patch-file\` each take one regular file (not a directory) inside: ${target.manifestRoots.join(', ')}`);
    } else {
      lines.push('- File flags (`-f`, `--patch-file`) are refused: this cluster has no manifest folders configured.');
    }
    if (Array.isArray(target.fileRoots) && target.fileRoots.length > 0) {
      lines.push(`- \`--from-file\` (only with \`create configmap\`, unless a rule writes \`--from-file\`) takes the absolute path of one file, or of one folder for the regular files directly in it, inside: ${target.fileRoots.join(', ')}`);
    } else {
      lines.push('- `--from-file` is refused: this cluster has no file folders configured.');
    }
    if (target.state !== 'up') {
      lines.push(`- Connection state is \`${target.state}\`: calls may fail until the user fixes it.`);
    }
    if (target.review === true) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'kubectl',
    nameKey: 'cluster',
    detailKey: 'args',
    detailIsArray: true,
    definition: {
      name: 'kubectl',
      description: 'Run kubectl against an open Kubernetes cluster. The arguments are checked against that cluster\'s allowlist.',
      inputSchema: {
        type: 'object',
        required: ['cluster', 'args'],
        additionalProperties: false,
        properties: {
          cluster: { type: 'string', description: 'Target name from list_targets' },
          args: {
            type: 'array',
            items: { type: 'string' },
            minItems: 1,
            description: 'kubectl arguments, verb first, one array element per argument, e.g. ["get","pods","-n","web"]',
          },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
};
