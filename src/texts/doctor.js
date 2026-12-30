// The texts of ksproxy doctor: its rows, its last line, and the results of the checks that the kinds with a shared
// engine give it (src/kinds/engines/doctor.js; the trial of start gives the same). A text is printed by sayText of
// src/texts/say.js, never written at the call. The forms are those of docs/LANGUAGE.md. The last line stands in
// FIXED_TEXTS of src/texts/status.js, as scripts read it. The words of a kind's own check stay in the file of the kind.

export const DOCTOR_TEXTS = Object.freeze({
  // The rows of the run and of each project.
  extraCas: 'extra CAs',
  inventoryOf: '{project} inventory',
  loadedFile: 'loaded "{file}"',
  sessionOpen: 'a session of project {project} is running (pid {pid}): start would stop here; run ksproxy status to see it',
  noSession: 'no session is running',
  alreadyRunning: 'already running (pid {pid})',
  nothingToCheck: '{what}: nothing to check',
  unknownName: 'unknown target "{name}"; known targets: {known}',
  namedFiles: 'a file that the inventory names',
  leftPrivate: 'private files of an earlier ksproxy start are left in its session folder; the next ksproxy start removes them',
  stoppedRun: 'stopped: {why}',
  firstServerFailed: 'its first server failed: {why}',
  helperFailed: 'the ssh helper could not start: {why}',
  serverVersion: 'server {version}',
  // The checks of the engines.
  loginRefused: 'authentication failed',
  serverRefused: 'connection refused',
  notConnected: 'could not connect',
  notConnectedWhy: 'could not connect: {why}',
  checkStopped: 'stopped',
  checkLate: 'timed out',
  httpLoginFailed: ': authentication failed',
  httpRefused: ': refused',
  httpStatus: 'HTTP {status} from {request}{why}',
  httpUnexpected: 'HTTP {status} from {request}, but the answer was not as expected',
  programNotStarted: '{name} could not be started',
  programExit: '{name} exited with code {code}',
  programUnexpected: '{name} printed output that was not as expected',
  noPong: 'the server did not answer PONG',
  serverError: 'the server answered with an error',
});
