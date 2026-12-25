import {
  firstRefusal, fixedItem, httpServiceKind, plainSegment,
} from '../engines/http-service.js';
import { OVERRIDE_ENDINGS, OVERRIDE_NAMES_NOTE } from '../http/index.js';
import { ICONS } from '../../icons.js';

const ADMIN_AREAS = [
  'users', 'permissions', 'topic-permissions', 'user-limits', 'vhost-limits', 'parameters', 'global-parameters', 'policies',
  'operator-policies', 'vhosts', 'auth', 'reset',
];
const READ_METHODS = ['GET', 'HEAD'];

// Every fixed refusal of a rabbitmq request, in the order they are checked, each with the words it tests
// (fixedItem: 0 the method, i + 1 the segment i). Segments are compared decoded and in lower case. Only the
// management API is spoken: a path whose first segment is not api is refused unless a rule names that segment, and
// the root, which has no segment to name, always. The other refusals test the segments api and the area.
export function fixedRefusals({ method, segments }) {
  const plain = segments.map(plainSegment);
  const [first, area] = plain;
  const last = plain.at(-1);
  const lastAt = plain.length;
  const notApi = 'a path that does not start with /api';
  if (plain.length === 0) return [fixedItem(notApi, 'not an api path', [], { closed: true })];
  if (first !== 'api') return [fixedItem(notApi, 'not an api path', [1])];
  const found = [];
  if (area === 'definitions' && method !== 'GET') found.push(fixedItem(`${method} on /api/definitions`, 'definitions write refused', [0, 1, 2]));
  if (ADMIN_AREAS.includes(area) && !READ_METHODS.includes(method)) found.push(fixedItem(`${method} on /api/${area}`, 'admin write refused', [0, 1, 2]));
  if (area === 'queues' && last === 'get') found.push(fixedItem('taking messages off a queue', 'queue get refused', [1, 2, lastAt]));
  if (area === 'queues' && last === 'contents' && method === 'DELETE') found.push(fixedItem('purging a queue', 'queue purge refused', [0, 1, 2, lastAt]));
  if (area === 'exchanges' && last === 'publish') found.push(fixedItem('publishing a message', 'publish refused', [1, 2, lastAt]));
  return found;
}

// The first fixed refusal that the rule does not pass (firstRefusal): { reason, short }, or null. named and endings
// are those of the rule; without them nothing is named.
export function fixedRefusal(request, named, endings) {
  return firstRefusal(fixedRefusals(request), 'rabbitmq', named, endings);
}

export default httpServiceKind({
  key: 'rabbitmq',
  flag: 'mq',
  label: 'mq',
  glyph: ICONS.mq,
  word: 'rabbitmq',
  noun: 'rabbitmq target',
  countNoun: 'rabbitmq target(s)',
  title: 'RabbitMQ target',
  apiKey: false,
  example: 'GET /api/queues',
  sample: [{
    name: 'mq-prod',
    url: 'https://mq.internal.example.com:15671',
    userEnv: 'MQ_USER',
    passwordEnv: 'MQ_PASSWORD',
    description: 'management API, read only',
    allow: ['GET /api/overview', 'GET /api/queues/...', 'GET /api/exchanges/...', 'GET /api/nodes'],
  }],
  doctorPath: '/api/whoami',
  // A user name in the answer is a good answer; the line says that it is there, never the name.
  doctorDescribe: (body) => (typeof body.name === 'string' && body.name !== '' ? 'the user is known' : null),
  toolName: 'rabbitmq_request',
  toolBullet: '- `rabbitmq_request { target, method, path, query?, body?, timeout_seconds? }` - send one request to the management API of a RabbitMQ target.',
  toolDescription: 'Send one request to the management HTTP API of a RabbitMQ target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target\'s allowlist and logged.',
  refusedNote: 'Only the management HTTP API is spoken. Refused: a path that does not start with `/api`, any method but GET or HEAD on users, permissions, topic-permissions, user-limits, vhost-limits, parameters, global-parameters, policies, operator-policies, vhosts, auth and reset, any method but GET on definitions, taking messages off a queue (a path under queues that ends in get), purging a queue (DELETE on a path under queues that ends in contents) and publishing (a path under exchanges that ends in publish).',
  endings: OVERRIDE_ENDINGS('a rabbitmq'),
  endingsNote: OVERRIDE_NAMES_NOTE,
  vhostSegment: true,
  vhostNote: 'The default virtual host `/` is written as the one path segment `%2F`, for example `GET /api/queues/%2F/orders`; a rule names it as `%2F` too, and `*` and `...` match it. No other encoded slash is accepted.',
  fixedRefusal,
});
