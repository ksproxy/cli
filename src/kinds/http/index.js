import {
  describeAllow, isRegexRule, markedWith, readerTrace,
} from '../../allowlist.js';
import { requestPlaces } from '../../spans.js';
import {
  InventoryError, addressHidden, addressWarnings, checkAllow, checkHeaderFields, checkKeys, checkReview, checkSecretVariable, headerWarnings,
  isObject, plainHttpWarnings, shownAddress,
} from '../../checks.js';
import { hostAnswers } from './reach.js';
import {
  blockField, blockLines, checkHttpBlock, httpBlockRefusal, httpRuleWarnings,
} from '../engines/http-block.js';
import { clip } from '../../text.js';
import { REVIEWED } from '../shared.js';
import {
  BODY_WORD, METHOD_OVERRIDES, PAGING_HINT, authHeader, authProblem, authSecrets, connectOf, decideRequest, encodedForms,
  endingProblem, extraHeaders, headerNameProblem, headerNameWarnings, readRequest, requestRefusal, reviewWords, ruleEndings, ruleProblem,
  secretHeadersProblem, send, splitRule, trimmedForms, urlAddress, validateBaseUrl,
} from '../engines/http.js';

const HTTP_KEYS = ['name', 'baseUrl', 'auth', 'description', 'allow', 'block', 'review', 'headers', 'secretHeaders'];
const AUTH_FORMS = [['bearerEnv'], ['basicUserEnv', 'basicPasswordEnv'], ['headerName', 'headerEnv'], ['scheme', 'tokenEnv']];
// The scheme of the scheme form: letters and "-", then, when the service wants it, one space and name= ("Token token="); 32
// characters at most; empty sends the key alone.
const SCHEME_RE = /^(?:[A-Za-z-]+(?: [A-Za-z-]+=)?)?$/;
const MAX_SCHEME = 32;
const SCHEME_USE = {
  bearer: 'is sent by "bearerEnv": use auth {"bearerEnv": NAME}',
  basic: 'is sent by "basicUserEnv" and "basicPasswordEnv": use auth {"basicUserEnv": NAME, "basicPasswordEnv": NAME}',
};
const HOLDS = {
  bearerEnv: 'the token', basicUserEnv: 'the user name', basicPasswordEnv: 'the password', headerEnv: 'the header value', tokenEnv: 'the key',
};
// What a warning for a secret in the address says is done with it.
export const ADDRESS_WHY = 'the log, session.json and the answers show it as [hidden], but the inventory file holds it as written; a secret that must stay private belongs in a variable that the auth fields name';
const NOT_FOR_REVIEW = 'a request with a body is not sent to the reviewer, who cannot see the body';
const MAX_AUDITED_QUERY = 1024;
const QUERY_TYPES = ['string', 'number', 'boolean'];
// The note on the query for the agent, shared with the kinds built by httpServiceKind.
export const QUERY_NOTE = 'The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are refused in any letter case, unless a rule names the exact name with `+query:NAME`. A reviewer and the log see the query.';
// The endings of a rule, for the agent notes of every kind on the http engine, with what +key: and +query: name there.
export const endingsNote = (names) => `A rule that ends in \`+body\` allows, and needs, a JSON body. ${names} A method other than GET, HEAD, POST, PUT, DELETE and PATCH, and a body on GET or HEAD, need a rule that names the method.`;
// What +query: names on a target that refuses no body key, http and rabbitmq.
export const OVERRIDE_NAMES_NOTE = '`+query:NAME` names one of the method override names of the query, which are refused otherwise; no body key is refused, so a rule takes no `+key:`.';
// What a +key: or +query: ending may name on a target that refuses no body key: the method override names.
export const OVERRIDE_ENDINGS = (word) => ({
  key: () => false,
  keysText: `${word} target refuses no key of the body, so a rule takes no +key:`,
  queryNames: METHOD_OVERRIDES,
  formText: ' and +query:NAME to name a query name',
});
// The text of the inventory error for a word rule that is not a method and a path.
const RULE_FORM = 'an http rule is a method and a path, for example GET /api/search, and may end in +body to allow a JSON body and +query:NAME to name a query name';

const sameKeys = (form, keys) => form.length === keys.length && form.every((key) => keys.includes(key));

// The auth of a target in one of its three forms, with the keys in a fixed order, or null without auth.
function checkAuth(auth, where) {
  if (auth === undefined) return null;
  const at = `${where}: auth`;
  const form = isObject(auth) ? AUTH_FORMS.find((f) => sameKeys(f, Object.keys(auth))) : undefined;
  if (form === undefined) {
    throw new InventoryError(`${at}: must be {"bearerEnv": NAME}, {"basicUserEnv": NAME, "basicPasswordEnv": NAME}, {"headerName": HEADER, "headerEnv": NAME} or {"scheme": SCHEME, "tokenEnv": NAME}`);
  }
  if (form[0] === 'scheme') {
    const { scheme } = auth;
    const word = typeof scheme === 'string' ? scheme.split(' ')[0].toLowerCase() : '';
    if (SCHEME_USE[word] !== undefined) throw new InventoryError(`${at}.scheme: ${scheme.split(' ')[0]} ${SCHEME_USE[word]}`);
    if (typeof scheme !== 'string' || scheme.length > MAX_SCHEME || !SCHEME_RE.test(scheme)) {
      throw new InventoryError(`${at}.scheme: must be letters and "-", at most 32 characters, and then, when the service wants it, one space and name= (Token token=); "" sends the key alone`);
    }
  }
  if (form[0] === 'headerName') {
    const problem = headerNameProblem(auth.headerName);
    if (problem !== null) throw new InventoryError(`${at}.headerName: ${problem}`);
  }
  for (const key of form.filter((k) => k.endsWith('Env'))) checkSecretVariable(auth[key], `${at}.${key}`, HOLDS[key]);
  return Object.fromEntries(form.map((key) => [key, auth[key]]));
}

// A word rule of an http target is a request line: METHOD /path and its endings (ruleProblem).
function checkRules(allow, where) {
  if (!Array.isArray(allow)) return;
  allow.forEach((rule, i) => {
    const problem = isRegexRule(rule) ? null : ruleProblem(rule, RULE_FORM) ?? endingProblem(splitRule(rule), OVERRIDE_ENDINGS('an http'));
    if (problem !== null) throw new InventoryError(`${where}: allow[${i}]: ${problem}`);
  });
}

// A header name that auth gives (the header form) may not be given in headers or secretHeaders too, in any letter case: the
// request would carry the name twice.
function sameHeaderName(auth, fields, where) {
  const name = auth?.headerName?.toLowerCase();
  for (const field of ['secretHeaders', 'headers']) {
    const twin = Object.keys(fields[field] ?? {}).find((other) => other.toLowerCase() === name);
    if (twin !== undefined) throw new InventoryError(`${where}: ${field}["${twin}"]: the name is also given in auth.headerName; names that differ only in letter case are the same name`);
  }
}

function authText(auth) {
  if (auth === null) return 'no auth';
  if (auth.bearerEnv !== undefined) return `bearer token from ${auth.bearerEnv}`;
  if (auth.basicUserEnv !== undefined) return `basic auth from ${auth.basicUserEnv} and ${auth.basicPasswordEnv}`;
  if (auth.scheme !== undefined) return `key ${auth.scheme === '' ? 'alone' : `with scheme ${auth.scheme}`} from ${auth.tokenEnv}`;
  return `header ${auth.headerName} from ${auth.headerEnv}`;
}

// The query as the audit entry keeps it: encoded as it would be sent, a value of another type as (invalid), clipped.
function auditedQuery(query) {
  if (!isObject(query)) return '(invalid)';
  const pairs = Object.entries(query).map(([name, value]) => [name, QUERY_TYPES.includes(typeof value) ? String(value) : '(invalid)']);
  return clip(new URLSearchParams(pairs).toString(), MAX_AUDITED_QUERY);
}

// The custom http kind: a target the user defines in the inventory, brokered by ksproxy start, which holds the
// credential and sends the request through the http engine.
export default {
  key: 'http',
  flag: 'http',
  label: 'http',
  word: 'http',
  noun: 'http target',
  countNoun: 'http target(s)',
  brokered: true,
  sample: [{
    name: 'grafana',
    baseUrl: 'https://grafana.example.com',
    auth: { bearerEnv: 'GRAFANA_TOKEN' },
    description: 'dashboards, read only',
    allow: ['GET /api/search', 'GET /api/dashboards/uid/*'],
  }],
  validate(entry, where, { reviewers }) {
    checkKeys(entry, HTTP_KEYS, where);
    const baseUrl = validateBaseUrl(entry.baseUrl, `${where}: baseUrl`);
    const auth = checkAuth(entry.auth, where);
    const headerFields = checkHeaderFields(entry, where, { mcp: false });
    sameHeaderName(auth, headerFields, where);
    const allow = checkAllow(entry, where);
    checkRules(allow, where);
    const block = checkHttpBlock(entry, where, 'GET /api/search');
    return {
      kind: 'http',
      name: entry.name,
      baseUrl,
      auth,
      ...headerFields,
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  secrets(target) {
    const own = authSecrets(target.auth);
    return { ...own, env: [...new Set([...own.env, ...Object.values(target.secretHeaders ?? {})])] };
  },
  // The warnings of start and check: those of the rules, the block rules first, and one for plain http to a host that
  // is not this machine.
  ruleWarnings(target) {
    const header = target.auth?.headerName === undefined ? [] : headerNameWarnings(target.auth.headerName, 'auth.headerName');
    return [
      ...httpRuleWarnings(target), ...plainHttpWarnings(target.baseUrl, 'baseUrl'), ...header,
      ...addressWarnings(target.baseUrl, 'baseUrl', ADDRESS_WHY), ...headerWarnings(target.headers),
    ];
  },
  openingMessage(target) {
    return `${shownAddress(target.baseUrl)}, ${authText(target.auth)}`;
  },
  // The service address for a tunnel: the host and port of baseUrl, which holds no secret.
  tunnelTo(target) {
    return urlAddress(target.baseUrl);
  },
  // An https target always checks the certificate, against the real host, as without a tunnel.
  tunnelChecksCertificate(target) {
    return new URL(target.baseUrl).protocol === 'https:';
  },
  // What open would refuse in these values, before it connects anywhere, as its text, which names the source and never a
  // value: for ksproxy validate.
  valueProblem(target, secrets) {
    return authProblem(target.auth, secrets) ?? secretHeadersProblem(target.secretHeaders, secrets);
  },
  open(target, { secrets }) {
    const problem = authProblem(target.auth, secrets) ?? secretHeadersProblem(target.secretHeaders, secrets);
    return problem === null ? { ok: true, extras: {} } : { ok: false, error: problem };
  },
  // The check of ksproxy doctor: the host answers on its port, through the tunnel when the target has one. No request
  // of the service and no credential is sent.
  doctor(opened, { timeoutMs, signal }) {
    return hostAnswers(new URL(opened.target.baseUrl), { timeoutMs, signal, tunnel: opened.tunnel });
  },
  record(opened, { reviewed }) {
    const { target } = opened;
    return {
      kind: 'http',
      name: target.name,
      description: target.description,
      allow: target.allow,
      ...blockField(target),
      baseUrl: shownAddress(target.baseUrl),
      auth: target.auth,
      ...(target.headers === undefined ? {} : { headers: Object.keys(target.headers) }),
      ...(target.secretHeaders === undefined ? {} : { secretHeaders: Object.keys(target.secretHeaders) }),
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  downMessage() {
    return 'the call service is not answering';
  },
  backMessage: 'the call service is back',
  decide(target, input) {
    let request;
    try {
      request = readRequest(input);
    } catch (err) {
      return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
    }
    const blocked = httpBlockRefusal(request, target.block);
    if (blocked !== null) return blocked;
    const checkOf = (one) => (words, named, rule) => requestRefusal(one, named, ruleEndings(rule));
    const decision = decideRequest(request, target.allow, checkOf);
    // A refusal of a check, as the reader's, carries no words and never reaches a reviewer.
    if (!decision.allowed && decision.unmatched === undefined) return decision;
    const argv = reviewWords(request);
    if (decision.allowed || request.body === undefined) return { ...decision, argv };
    return { ...decision, argv, notReviewed: NOT_FOR_REVIEW };
  },
  // The places of the words of a request in the request as the log shows it (detailText of what auditedDetail keeps).
  wordPlaces(input) {
    return requestPlaces(input, this.tool.detailText(this.tool.auditedDetail(input)));
  },
  async perform(target, decision, {
    secrets, timeoutMs, maxBytes, signal, input, opened,
  }) {
    const request = readRequest(input);
    return send({
      baseUrl: opened.target.baseUrl, headers: { ...extraHeaders(opened.target, secrets), ...authHeader(target.auth, secrets) }, ...request, timeoutMs, maxBytes, signal, ...connectOf(opened),
    });
  },
  // The base64 credential of basic auth and the secrets as a JSON body shows them, which the core hides with the values.
  hiddenForms(target, secrets) {
    return encodedForms(target.auth, secrets, target.secretHeaders === undefined ? [] : Object.values(secrets).flatMap(trimmedForms));
  },
  // The pieces of the address that look like a secret, from the opened entry: the session record shows them as [hidden].
  hiddenNow(opened) {
    return addressHidden(opened?.target?.baseUrl);
  },
  // ksproxy check http NAME METHOD PATH [+body]: the words as the request the tool would get.
  checkInput(words) {
    const [method, path, ...more] = words;
    if (more.length === 0) return { method, path };
    const rest = more.join(' ');
    return { method, path, body: rest === BODY_WORD ? {} : rest };
  },
  toolBullet: '- `http_request { target, method, path, query?, body?, timeout_seconds? }` - send one HTTP request to an http target.',
  cutHint: PAGING_HINT,
  agentSection(target) {
    const lines = [
      `### http target \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`http_request\` with \`target: "${target.name}"\`. The user fixed the host; give the method, the path from "/", and optionally a query object and a JSON body.`,
      `- Allowed requests: ${describeAllow(target.allow)}`,
      ...blockLines(target),
    ];
    if (target.allow !== 'any') {
      lines.push(`- A rule is a method and a path. \`*\` matches one path segment and \`...\` the rest of the path. ${endingsNote(OVERRIDE_NAMES_NOTE)} The query is not checked against the rules.`);
    }
    lines.push(`- You cannot set headers, and redirects are not followed. ${QUERY_NOTE} The reply is the status, the content type and the body as text.`);
    if (target.review) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'http_request',
    nameKey: 'target',
    detailKey: 'request',
    detailIsArray: false,
    detailShape: 'object',
    // The request as the audit entry records it: the method, the path, the query when one was given, and whether a
    // body was sent. Never the body or a header.
    auditedDetail(detail) {
      return {
        method: typeof detail.method === 'string' ? clip(detail.method, 20) : null,
        path: typeof detail.path === 'string' ? clip(detail.path, 512) : null,
        ...(detail.query === undefined ? {} : { query: auditedQuery(detail.query) }),
        body: detail.body !== undefined,
      };
    },
    detailText(recorded) {
      if (typeof recorded.method !== 'string' || typeof recorded.path !== 'string') return '(invalid)';
      const query = typeof recorded.query === 'string' && recorded.query !== '' ? `?${recorded.query}` : '';
      return `${recorded.method} ${recorded.path}${query}${recorded.body === true ? ` ${BODY_WORD}` : ''}`;
    },
    definition: {
      name: 'http_request',
      description: 'Send one HTTP request to an http target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target\'s allowlist and logged.',
      inputSchema: {
        type: 'object',
        required: ['target', 'method', 'path'],
        additionalProperties: false,
        properties: {
          target: { type: 'string', description: 'Target name from list_targets' },
          method: { type: 'string', pattern: '^[A-Za-z]{1,20}$', description: 'GET, HEAD, POST, PUT, DELETE or PATCH, or another method that a rule names' },
          path: { type: 'string', description: 'The path under the target\'s base URL, starting with "/", without a query or fragment' },
          query: {
            type: 'object',
            description: 'Query parameters, each a string, a number or true or false',
            additionalProperties: { type: ['string', 'number', 'boolean'] },
          },
          body: { type: ['object', 'array'], description: 'A JSON body, only for a request that a rule ending in +body allows' },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
};
