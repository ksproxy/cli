import {
  describeAllow, isRegexRule, markedWith, readerTrace,
} from '../../allowlist.js';
import {
  InventoryError, addressHidden, addressWarnings, checkAllow, checkKeys, checkReview, checkSecretVariable, plainHttpWarnings,
  shownAddress,
} from '../../checks.js';
import { REVIEWED } from '../shared.js';
import { DOCTOR_MAX_BYTES, hiddenOf, httpVerdict } from './doctor.js';
import httpKind, { ADDRESS_WHY, QUERY_NOTE, endingsNote } from '../http/index.js';
import {
  blockField, blockLines, checkHttpBlock, httpBlockRefusal, httpRuleWarnings,
} from './http-block.js';
import {
  PAGING_HINT, authHeader, authProblem, authSecrets, connectOf, decideRequest, encodedForms, endingProblem, notNamed,
  readRequest, requestRefusal, reviewWords, ruleEndings, ruleProblem, send, splitRule, urlAddress, validateBaseUrl,
} from './http.js';

// The shape that two brokered kinds on the http engine share: elasticsearch and rabbitmq. A kind gives its names, its
// sample, its notes and its fixed refusals; this file gives the inventory checks for url and the auth fields, the
// session, the decision and the one request. The fixed refusals run before any rule.

const NOT_FOR_REVIEW = 'a request with a body is not sent to the reviewer, who cannot see the body';
const PERCENT = /%([0-9A-Fa-f]{2})/g;

// The names of no rule, for a fixed refusal that is asked without one.
const NO_ENDINGS = { keys: [], queries: [] };

// A path segment as a fixed refusal compares it: percent-encodings decoded, lower case.
export const plainSegment = (segment) => segment
  .replace(PERCENT, (_, hex) => String.fromCharCode(Number.parseInt(hex, 16)))
  .toLowerCase();

// The auth of an entry: basic from userEnv and passwordEnv, an API key from apiKeyEnv, or null. Both forms is an error.
function readAuth(entry, where) {
  const user = entry.userEnv !== undefined;
  const password = entry.passwordEnv !== undefined;
  const apiKey = entry.apiKeyEnv !== undefined;
  if (apiKey && (user || password)) {
    throw new InventoryError(`${where}: give userEnv and passwordEnv, or apiKeyEnv, not both`);
  }
  if (user !== password) throw new InventoryError(`${where}: userEnv and passwordEnv must be given together`);
  if (apiKey) return { apiKeyEnv: checkSecretVariable(entry.apiKeyEnv, `${where}: apiKeyEnv`, 'the API key') };
  if (!user) return null;
  return {
    basicUserEnv: checkSecretVariable(entry.userEnv, `${where}: userEnv`, 'the user name'),
    basicPasswordEnv: checkSecretVariable(entry.passwordEnv, `${where}: passwordEnv`, 'the password'),
  };
}

// The auth as the engine's helpers know it: an API key is a header form with one value that must be printable ASCII.
const engineAuth = (auth) => (auth !== null && auth.apiKeyEnv !== undefined
  ? { headerName: 'x-api-key', headerEnv: auth.apiKeyEnv }
  : auth);


function headersOf(auth, secrets) {
  if (auth !== null && auth.apiKeyEnv !== undefined) return { authorization: `ApiKey ${secrets[auth.apiKeyEnv]}` };
  return authHeader(auth, secrets);
}

function authText(auth) {
  if (auth === null) return 'no auth';
  if (auth.apiKeyEnv !== undefined) return `API key from ${auth.apiKeyEnv}`;
  return `basic auth from ${auth.basicUserEnv} and ${auth.basicPasswordEnv}`;
}

// A fixed refusal of a kind, as the kind lists it: what is refused and the short text; the words of the request that
// it tests (indexes into requestWords: 0 the method, i + 1 the segment i), and the body key or the query name it
// tests; closed when no rule can pass it.
export const fixedItem = (what, short, words, extra = {}) => ({
  what, short, words, ...extra,
});

// Whether a rule passes a fixed refusal: it is not closed, it tests something, and the rule names every word it tests,
// the body key by +key: and the query name by +query:, each with the exact name.
function passes({
  words, key, query, closed,
}, named, { keys, queries }) {
  const tested = words.length + (key === undefined ? 0 : 1) + (query === undefined ? 0 : 1);
  return closed !== true && tested > 0 && words.every((i) => named[i] === true)
    && (key === undefined || keys.includes(key)) && (query === undefined || queries.includes(query));
}

// The first fixed refusal of the list that the rule does not pass, as { reason, short }, or null; one that a rule can
// pass is notNamed, with what it refuses, for decideRequest. Nothing is named by default, so each refusal of the list
// counts. word is the kind's word for the reason.
export function firstRefusal(items, word, named = [], endings = NO_ENDINGS) {
  const item = items.find((one) => !passes(one, named, endings));
  if (item === undefined) return null;
  if (item.closed === true) return { reason: `${item.what} is refused for every ${word} target, whatever the rules say.`, short: item.short };
  return notNamed(`${item.what} is not allowed here`, item.short);
}

// A word rule is a request line: METHOD /path and its endings (ruleProblem), and each +key: and +query: ending names
// a thing that the kind refuses (endingProblem with the kind's endings).
function checkRules(allow, where, example, pathOptions, endings) {
  if (!Array.isArray(allow)) return;
  const form = `a rule is a method and a path, for example ${example}, and may end in +body to allow a JSON body${endings.formText}`;
  allow.forEach((rule, i) => {
    const problem = isRegexRule(rule) ? null : ruleProblem(rule, form, pathOptions) ?? endingProblem(splitRule(rule, pathOptions), endings);
    if (problem !== null) throw new InventoryError(`${where}: allow[${i}]: ${problem}`);
  });
}

// spec: key, flag, label, word, noun, countNoun, apiKey (whether apiKeyEnv is a field), sample, example (a rule),
// toolName, toolDescription, toolBullet, title, refusedNote (one sentence for the notes), fixedRefusal(request, named,
// endings) (the first fixed refusal that the rule does not pass, or null), endings (what a +key: and a +query: ending
// may name, for endingProblem) and endingsNote (the same in a sentence for the agent),
// doctorPath and doctorDescribe (the fixed GET of the doctor check and the detail of its JSON answer, or null),
// vhostSegment (whether a path segment may be exactly %2F, for RabbitMQ's default virtual host) with vhostNote.
export function httpServiceKind(spec) {
  const keys = ['name', 'url', 'userEnv', 'passwordEnv', ...(spec.apiKey ? ['apiKeyEnv'] : []), 'description', 'allow', 'block', 'review'];
  const pathOptions = { vhostSegment: spec.vhostSegment === true };
  return {
    key: spec.key,
    flag: spec.flag,
    label: spec.label,
    word: spec.word,
    noun: spec.noun,
    countNoun: spec.countNoun,
    brokered: true,
    sample: spec.sample,
    validate(entry, where, { reviewers }) {
      checkKeys(entry, keys, where);
      const baseUrl = validateBaseUrl(entry.url, `${where}: url`);
      const auth = readAuth(entry, where);
      const allow = checkAllow(entry, where);
      checkRules(allow, where, spec.example, pathOptions, spec.endings);
      const block = checkHttpBlock(entry, where, spec.example, pathOptions);
      return {
        kind: spec.key,
        name: entry.name,
        baseUrl,
        auth,
        description: entry.description ?? '',
        allow,
        block,
        ...checkReview(entry, where, reviewers, allow, { programs: false }),
      };
    },
    secrets(target) {
      return authSecrets(engineAuth(target.auth));
    },
    // The warnings of start and check: those of the rules, the block rules first, and one for plain http to a host
    // that is not this machine.
    ruleWarnings(target) {
      return [
        ...httpRuleWarnings(target, pathOptions), ...plainHttpWarnings(target.baseUrl, 'url'), ...addressWarnings(target.baseUrl, 'url', ADDRESS_WHY),
      ];
    },
    openingMessage(target) {
      return `${shownAddress(target.baseUrl)}, ${authText(target.auth)}`;
    },
    // The service address for a tunnel: the host and port of url, which holds no secret.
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
      return authProblem(engineAuth(target.auth), secrets);
    },
    open(target, { secrets }) {
      const problem = authProblem(engineAuth(target.auth), secrets);
      return problem === null ? { ok: true, extras: {} } : { ok: false, error: problem };
    },
    record(opened, { reviewed }) {
      const { target } = opened;
      return {
        kind: spec.key,
        name: target.name,
        description: target.description,
        allow: target.allow,
        ...blockField(target),
        baseUrl: shownAddress(target.baseUrl),
        auth: target.auth,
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
        request = readRequest(input, pathOptions);
      } catch (err) {
        return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
      }
      const blocked = httpBlockRefusal(request, target.block, pathOptions);
      if (blocked !== null) return blocked;
      const checkOf = (one) => (words, named, rule) => {
        const endings = ruleEndings(rule, pathOptions);
        return requestRefusal(one, named, endings) ?? spec.fixedRefusal(one, named, endings);
      };
      const decision = decideRequest(request, target.allow, checkOf, pathOptions);
      // A refusal of a check carries no words and never reaches a reviewer.
      if (!decision.allowed && decision.unmatched === undefined) return decision;
      const argv = reviewWords(request);
      if (decision.allowed || request.body === undefined) return { ...decision, argv };
      return { ...decision, argv, notReviewed: NOT_FOR_REVIEW };
    },
    async perform(target, decision, {
      secrets, timeoutMs, maxBytes, signal, input, opened,
    }) {
      const request = readRequest(input, pathOptions);
      return send({
        baseUrl: opened.target.baseUrl, headers: headersOf(target.auth, secrets), ...request, timeoutMs, maxBytes, signal, ...connectOf(opened),
      });
    },
    // The base64 credential of basic auth and the secrets as a JSON body shows them, which the core hides with the values.
    hiddenForms(target, secrets) {
      return encodedForms(engineAuth(target.auth), secrets);
    },
    // The pieces of the address that look like a secret, from the opened entry: the session record shows them as [hidden].
    hiddenNow(opened) {
      return addressHidden(opened?.target?.baseUrl);
    },
    // The doctor check: the one fixed GET of the spec through the same send, never a rule of the agent; through the
    // tunnel when the entry has one, the entry of the trial at start ({ kind, target } and the tunnel) included.
    async doctor(opened, { secrets, timeoutMs, signal }) {
      const { target } = opened;
      const request = readRequest({ method: 'GET', path: spec.doctorPath }, pathOptions);
      const result = await send({
        baseUrl: target.baseUrl,
        headers: headersOf(target.auth, secrets),
        ...request,
        timeoutMs,
        maxBytes: DOCTOR_MAX_BYTES,
        signal,
        ...connectOf(opened),
      });
      return httpVerdict(result, {
        request: `GET ${spec.doctorPath}`,
        describe: spec.doctorDescribe,
        hidden: hiddenOf(secrets, [...encodedForms(engineAuth(target.auth), secrets), ...addressHidden(target.baseUrl)]),
        signal,
      });
    },
    checkInput: httpKind.checkInput,
    toolBullet: spec.toolBullet,
    cutHint: PAGING_HINT,
    agentSection(target) {
      const lines = [
        `### ${spec.title} \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
        '',
        `- Tool: \`${spec.toolName}\` with \`target: "${target.name}"\`. The user fixed the host; give the method, the path from "/", and optionally a query object and a JSON body.`,
        `- Allowed requests: ${describeAllow(target.allow)}`,
        ...blockLines(target),
      ];
      if (target.allow !== 'any') {
        const [method, path] = spec.example.split(' ');
        const split = [method, ...path.slice(1).split('/').map((segment) => `/${segment}`)].map((word) => `\`${word}\``).join(', ');
        lines.push(`- A rule is the method, then one word per path segment: \`${spec.example}\` is ${split}. \`*\` matches one path segment and \`...\` the rest of the path. ${endingsNote(spec.endingsNote)} The query is not checked against the rules.`);
      }
      if (pathOptions.vhostSegment) lines.push(`- ${spec.vhostNote}`);
      lines.push(`- ${spec.refusedNote} These are refused unless a rule names each word that they test, and a reviewer cannot allow them.`);
      lines.push(`- You cannot set headers, and redirects are not followed. ${QUERY_NOTE} The reply is the status, the content type and the body as text.`);
      if (target.review) lines.push(REVIEWED);
      return lines.join('\n');
    },
    tool: {
      name: spec.toolName,
      nameKey: 'target',
      detailKey: 'request',
      detailIsArray: false,
      detailShape: 'object',
      auditedDetail: httpKind.tool.auditedDetail,
      detailText: httpKind.tool.detailText,
      definition: {
        name: spec.toolName,
        description: spec.toolDescription,
        inputSchema: httpKind.tool.definition.inputSchema,
      },
    },
  };
}
