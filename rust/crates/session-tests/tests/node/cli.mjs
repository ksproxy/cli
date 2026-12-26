// The program of Node, as bin/ksproxy.js runs it, with two kinds of the JavaScript tests in the list of kinds, which
// need no server: the echo kind, that the Rust tests have as `stand_ins::EchoKind`, and the brokered kind `live`,
// that tests/socket.rs has as `Live`.
import { KINDS } from '../../../../../src/kinds/index.js';
import echo from '../../../../../test/fixtures/kind-echo.js';
import live from '../../../../../test/fixtures/kind-live.js';
import { openList } from '../../../../../src/start/started.js';

KINDS.push(echo, live);
openList(process.env, process);
(await import('../../../../../src/cli/cli.js')).runCli(process.argv.slice(2));
