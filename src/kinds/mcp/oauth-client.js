import path from 'node:path';
import { ensureDir, rootStateDir, vaultDir, writeFileAtomic } from '../../inventory/paths.js';
import { readFileOfStore } from '../../secrets/vault.js';
import {
  askJson, holdsHidden, loginUrlProblem, UNUSABLE,
} from './oauth-http.js';

// Step 3 of the browser login: the client id of ksproxy at one authorization server. It is registered once (dynamic
// registration, a public client) and kept in vault/clients.json, which is plain JSON: it holds no secret. A client
// secret that a server gives is never kept, returned or sent.

export const CLIENTS_FILE = 'clients.json';
export const MAX_CLIENTS = 100;

const NO_REGISTRATION = 'the authorization server offers no registration';
// The characters RFC 6749 allows in a client id, 1 to 1,024 of them.
export const CLIENT_ID_RE = /^[\x20-\x7e]{1,1024}$/;

const wellFormed = (entry) => entry !== null && typeof entry === 'object' && !Array.isArray(entry)
  && Object.keys(entry).length === 3
  && loginUrlProblem(entry.issuer) === null && loginUrlProblem(entry.redirectUri) === null
  && typeof entry.clientId === 'string' && CLIENT_ID_RE.test(entry.clientId);

// The remembered clients, oldest first. A file that is missing, cannot be read, is not JSON, is of another version or
// has one malformed entry counts as empty (and is written again whole at the next registration).
function readClients(file) {
  try {
    const bytes = readFileOfStore(file);
    if (bytes === null) return [];
    const doc = JSON.parse(bytes.toString('utf8'));
    const list = doc?.version === 1 && Array.isArray(doc.clients) ? doc.clients : null;
    return list !== null && list.length <= MAX_CLIENTS && list.every(wellFormed) ? list : [];
  } catch {
    return [];
  }
}

// The client id for this issuer and redirect address: { clientId } from the file, or from one registration that is
// then remembered (the newest MAX_CLIENTS entries are kept); or { error } with a fixed text. A write that fails does
// not lose the id: the next login registers again. A lost race of two processes costs at most one more registration.
// A client id that holds a hidden text (a value of a secret header of the target, or one of its forms) is not used: it
// would go into the browser address and the store.
export async function clientIdFor({ issuer, redirectUri, registration }, {
  env = process.env, fetchImpl, signal, hidden = [],
} = {}) {
  const file = path.join(vaultDir(env), CLIENTS_FILE);
  const clients = readClients(file);
  const known = clients.find((entry) => entry.issuer === issuer && entry.redirectUri === redirectUri);
  if (known !== undefined) return holdsHidden(known.clientId, hidden) ? { error: UNUSABLE } : { clientId: known.clientId };
  // The registration address was checked by discover (loginUrlProblem) and is not checked again here.
  if (registration === null) return { error: NO_REGISTRATION };
  const answer = await askJson(registration, {
    method: 'POST',
    json: {
      client_name: 'ksproxy',
      redirect_uris: [redirectUri],
      grant_types: ['authorization_code', 'refresh_token'],
      response_types: ['code'],
      token_endpoint_auth_method: 'none',
    },
    fetchImpl,
    signal,
  });
  if (answer.error !== undefined) return answer;
  if (answer.status < 200 || answer.status > 299) return { error: `the registration was refused (HTTP ${answer.status})` };
  const clientId = answer.body?.client_id;
  if (typeof clientId !== 'string' || !CLIENT_ID_RE.test(clientId) || holdsHidden(clientId, hidden)) return { error: UNUSABLE };
  // The file is read again: the request may have taken long, and another login may have written an entry meanwhile.
  const entry = { issuer, redirectUri, clientId };
  if (!wellFormed(entry)) return { clientId };
  const kept = [...readClients(file).filter((old) => old.issuer !== issuer || old.redirectUri !== redirectUri), entry].slice(-MAX_CLIENTS);
  try {
    ensureDir(rootStateDir(env));
    ensureDir(vaultDir(env));
    writeFileAtomic(file, `${JSON.stringify({ version: 1, clients: kept }, null, 2)}\n`);
  } catch {
    // not remembered: the next login registers again
  }
  return { clientId };
}
