// The program of Node, as bin/ksproxy.js runs it, with the echo kind of the JavaScript tests in the list of kinds: a
// kind that needs no server, and that the Rust tests have as `stand_ins::EchoKind`.
import { KINDS } from '../../../../../src/kinds/index.js';
import echo from '../../../../../test/fixtures/kind-echo.js';
import { openList } from '../../../../../src/started.js';

KINDS.push(echo);
openList(process.env, process);
(await import('../../../../../src/cli.js')).runCli(process.argv.slice(2));
