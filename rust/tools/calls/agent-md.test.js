// Calls for the recording of what no test of test/ calls from outside src/, so that the recorder would not see it.
// record.sh runs it after the tests; it is no test of the suite.
import test from 'node:test';
import { ADD_AGENTS, agentCommand } from '../../../src/cli/agent-md.js';

test('agentCommand, for each program', () => {
  for (const agent of ADD_AGENTS) {
    for (const [node, bin] of [['/usr/bin/node', '/opt/ksproxy/bin/ksproxy.js'], ['/opt/my dir/node', "/home/a b/it's/ksproxy.js"], ['/opt/ksproxy/ksproxy', null]]) {
      for (const which of [undefined, { project: 'shop' }, { everyProject: true }]) agentCommand(agent, node, bin, which);
    }
  }
});
