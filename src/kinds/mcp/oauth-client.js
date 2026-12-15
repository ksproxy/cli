import path from 'node:path';
import { ensureDir, rootStateDir, vaultDir, writeFileAtomic } from '../../paths.js';
import { readFileOfStore } from '../../vault.js';
import { askJson, loginUrlProblem, UNUSABLE } from './oauth-http.js';

// Step 3 of the browser login: the client id of ksproxy at one authorization server. It is registered once (dynamic
// registration, a public client) and kept in vault/clients.json, which is plain JSON: it holds no secret. A client
// secret that a server gives is never kept, returned or sent. With an own app of the owner (clientId on the target)
// nothing here is registered, read or kept.

export const CLIENTS_FILE = 'clients.json';
export const MAX_CLIENTS = 100;

const NO_REGISTRATION = 'the authorization server offers no registration';
// The characters RFC 6749 allows in a client id, 1 to 1,024 of them.
export const CLIENT_ID_RE = /^[\x20-\x7e]{1,1024}$/;

// The errors of a token address that refuse the client itself: the one of RFC 6749, and GitHub's.
export const CLIENT_ERRORS = Object.freeze(['invalid_client', 'incorrect_client_credentials']);
export const CLIENT_REFUSED = 'the authorization server refused the client id or its secret';

// Whether an answer of the token address refuses the client itself: an error of CLIENT_ERRORS with the status 400 or
// 401, or with 200 and no access token, as GitHub answers. An answer with an access token is never a refusal.
export function refusesClient({ status, body }) {
  const refusing = status === 400 || status === 401 || (status === 200 && body?.access_token === undefined);
  return refusing && CLIENT_ERRORS.includes(body?.error);
}

// What a request to the token address says of the client: its id, and the secret of the owner's own app when it has one.
export function clientForm(clientId, clientSecret) {
  return clientSecret === undefined ? { client_id: clientId } : { client_id: clientId, client_secret: clientSecret };
}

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
export async function clientIdFor({ issuer, redirectUri, registration }, { env = process.env, fetchImpl, signal } = {}) {
  const file = path.join(vaultDir(env), CLIENTS_FILE);
  const clients = readClients(file);
  const known = clients.find((entry) => entry.issuer === issuer && entry.redirectUri === redirectUri);
  if (known !== undefined) return { clientId: known.clientId };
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
  if (typeof clientId !== 'string' || !CLIENT_ID_RE.test(clientId)) return { error: UNUSABLE };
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
