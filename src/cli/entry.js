import { IN_PROGRAM, PART_VARIABLE } from './self.js';
import { openList } from '../start/started.js';

// What bin/ksproxy.js runs: the part of ksproxy that this process is (src/cli/self.js).

// What each part loads, when it is run.
export const PARTS = Object.freeze({
  cli: () => import('./cli.js'),
  page: () => import('../web/page-process.js'),
  askpass: () => import('../ssh-askpass.js'),
});

// The part that this process is, taken out of env so that no process started from it gets the variable.
function takePart(env) {
  const part = env[PART_VARIABLE];
  delete env[PART_VARIABLE];
  return part;
}

// Runs the part of ksproxy that proc is. The page gets its permission flags in NODE_OPTIONS from openPage
// (src/web/process.js), which Node has read by now.
export async function runEntry(proc, { inProgram = IN_PROGRAM, parts = PARTS } = {}) {
  const part = inProgram ? takePart(proc.env) : undefined;
  if (part === 'page') {
    delete proc.env.NODE_OPTIONS;
    (await parts.page()).runPage(proc);
  } else if (part === 'askpass') {
    const { main } = await parts.askpass();
    proc.exitCode = await main(proc.argv.slice(2), proc.env, (text) => proc.stdout.write(text));
  } else {
    // What this process starts is listed, and ended when it ends (src/start/started.js).
    openList(proc.env, proc);
    (await parts.cli()).runCli(proc.argv.slice(2));
  }
}
