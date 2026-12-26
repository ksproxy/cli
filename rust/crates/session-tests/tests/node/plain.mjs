// The program of Node with its own kinds and no other, as bin/ksproxy.js runs it.
import { openList } from '../../../../../src/start/started.js';

openList(process.env, process);
(await import('../../../../../src/cli/cli.js')).runCli(process.argv.slice(2));
