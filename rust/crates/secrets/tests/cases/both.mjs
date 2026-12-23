// The Node side of tests/both.rs: one JSON line on standard input for each call on the store, one JSON line back.
//   node both.mjs VAULT-ACCESS.JS
import path from 'node:path';
import readline from 'node:readline';
import { pathToFileURL } from 'node:url';

const { vaultAccess } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const terminal = { canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: 'pw \u00e9' }), note() {} };
let vault;

const calls = {
  // A new object on the store of `env`, which holds no key yet.
  open({ env, platform }) {
    vault = vaultAccess({ env, terminal, platform, scrypt: { N: 1024, r: 8, p: 1 } });
    return true;
  },
  write: ({ kind, name, value }) => vault.write(kind, name, value),
  read: ({ kind, name }) => vault.read(kind, name),
  remove: ({ kind, name }) => vault.remove(kind, name),
  list: () => vault.list(),
  // Many writes, reads and removes in a row, at the same moment as those of the other side.
  async burst({ who, times, damaged }) {
    let bad = 0;
    for (let i = 0; i < times; i += 1) {
      const all = [
        await vault.write('secret', `${who}_${i}`, `${who} ${i}`),
        await vault.write('secret', `SHARED_${i % 3}`, `${who} ${i}`),
        await vault.read('secret', `SHARED_${i % 3}`),
        i % 4 === 0 ? await vault.remove('secret', `${who}_${i}`) : {},
        i % 10 === 0 ? { listed: (await vault.list()).damaged?.length } : {},
      ];
      bad += all.filter((one) => one.error !== undefined || one.missing || one.removed === false || (Object.hasOwn(one, 'listed') && one.listed !== damaged)).length;
    }
    return { bad };
  },
};
for await (const line of readline.createInterface({ input: process.stdin })) {
  const call = JSON.parse(line);
  process.stdout.write(`${JSON.stringify(await calls[call.f](call))}\n`);
}
