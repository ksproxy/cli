import sea from 'node:sea';
import { fileURLToPath } from 'node:url';

// The program file of a release is Node's own program with ksproxy inside it, in one bundled module: there is no
// script file that node could run, so the program starts itself, and KSPROXY_PART names the part of ksproxy that the
// new process is: the page of ksproxy start --view, or the ssh password helper. The variable is for ksproxy's own
// processes; it is no command, and from npm it does nothing.

export const IN_PROGRAM = sea.isSea();
export const PART_VARIABLE = 'KSPROXY_PART';

// What each part loads, when it is run.
export const PARTS = Object.freeze({
  cli: () => import('./cli.js'),
  page: () => import('./web/page-process.js'),
  askpass: () => import('./ssh-askpass.js'),
});

// The path of a file of ksproxy, to give to another node; null inside a program file.
export function ownFile(url, inProgram = IN_PROGRAM) {
  return inProgram ? null : fileURLToPath(url);
}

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
    (await parts.cli()).runCli(proc.argv.slice(2));
  }
}
