// What ksproxy of Node reads from the inventory files of the configuration folder, for one project or the default.
//   node inventory.mjs NAME|default
import { KINDS } from '../../../../../src/kinds/index.js';
import echo from '../../../../../test/fixtures/kind-echo.js';
import { credentialFiles, loadInventory, routeKeyFiles } from '../../../../../src/inventory/inventory.js';
import { inventoryPath, withProject } from '../../../../../src/inventory/paths.js';
import { forwardsOf, forwardWarnings } from '../../../../../src/ports/portforward.js';
import { everySecretFile, otherInventories, usedPorts } from '../../../../../src/inventory/projects.js';

KINDS.push(echo);
const env = withProject(process.env, process.argv[2]);
const inventory = loadInventory(inventoryPath(env));
const names = {};
for (const { key } of KINDS) {
  if (inventory[key]?.length > 0) names[key] = inventory[key].map((target) => target.name);
}
const { files, problem } = everySecretFile(inventory, otherInventories(env));
process.stdout.write(`${JSON.stringify({
  names,
  forwards: forwardsOf(inventory),
  warnings: forwardWarnings(inventory),
  routeKeyFiles: routeKeyFiles(inventory),
  credentialFiles: credentialFiles(inventory),
  used: [...usedPorts(env).used],
  secretFiles: files,
  problem: problem ?? null,
})}\n`);
