import sea from 'node:sea';
import { fileURLToPath } from 'node:url';

// The program file of a release is Node's own program with ksproxy inside it, in one bundled module: there is no
// script file that node could run, so the program starts itself, and KSPROXY_PART names the part of ksproxy that the
// new process is: the page of ksproxy start --view, or the ssh password helper (src/cli/entry.js runs it). The variable is
// for ksproxy's own processes; it is no command, and from npm it does nothing. This file imports nothing of ksproxy:
// modules that decide what may run import it.

export const IN_PROGRAM = sea.isSea();
export const PART_VARIABLE = 'KSPROXY_PART';

// The path of a file of ksproxy, to give to another node; null inside a program file.
export function ownFile(url, inProgram = IN_PROGRAM) {
  return inProgram ? null : fileURLToPath(url);
}
