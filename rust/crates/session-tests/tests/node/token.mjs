// One call of src/token.js on the state folder, as the listener and `start --listen --new-token` of Node make it.
//   node token.mjs new | node token.mjs check TOKEN | node token.mjs use ADDRESS
import { checkToken, newToken, noteUse } from '../../../../../src/token.js';

const [call, argument] = process.argv.slice(2);
const answer = {
  new: () => newToken(process.env),
  check: () => checkToken(process.env, argument),
  use: () => noteUse(process.env, argument),
}[call]();
process.stdout.write(`${JSON.stringify(answer)}\n`);
