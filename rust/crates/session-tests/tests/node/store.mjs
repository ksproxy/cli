// One call on the store of the state folder, as `ksproxy` of Node makes it: with the settings that it has, and with
// stand-ins that no keychain answers, so that the passphrase is asked.
//   node store.mjs write NAME VALUE | node store.mjs read NAME
import { vaultAccess } from '../../../../../src/secrets/vault-access.js';

const terminal = { canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: 'pass phrase \u00e9' }), note() {} };
const vault = vaultAccess({ env: process.env, terminal });
const [call, name, value] = process.argv.slice(2);
const answer = call === 'write' ? await vault.write('secret', name, value) : await vault.read('secret', name);
process.stdout.write(`${JSON.stringify(answer)}\n`);
