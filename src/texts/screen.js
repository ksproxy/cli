// The texts of the screen of ksproxy start --interactive: its bar of keys, its boxes, its counts, its questions and the
// short lines after a key. A text is printed by sayText of src/texts/say.js, never written at the call. The column names of
// the table and the counts that the screen shares with ksproxy start stand in src/texts/status.js. An entry holds words only:
// the padding, the cut and the colour are of the screen. A question on the bottom line ends y/n, and the hidden one reads
// NAME (typed hidden): (docs/LANGUAGE.md).

export const SCREEN_TEXTS = Object.freeze({
  // The bar of keys, whole and in its short forms for a narrow window.
  barTable: ' ↑↓ select  v view  tab switch  t hide table  ? more  q quit',
  barTableShort: ' ↑↓  v view  tab switch  t table  ? more  q quit',
  barTableShorter: ' ↑↓  v view  tab  t table  ? more  q quit',
  barLog: ' ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit',
  barLogShort: ' ↑↓  v view  / search  f follow  tab switch  t table  ? more  q quit',
  barLogShorter: ' ↑↓  v view  / search  f follow  tab  t table  ? more  q quit',
  // The keys that close and scroll a box.
  screenCloseKeys: '{key} or Esc close',
  screenScrollKeys: '↑↓ PgUp PgDn scroll · {keys}',
  screenScrollShort: '↑↓ scroll · {keys}',
  // The header, the line under the table, the line under the log.
  screenHeader: ' ksproxy  {project}  running  {counts}',
  screenTargets: '{n} {n|target|targets}',
  screenDown: '{n} down',
  screenOpening: '{n} opening',
  screenRange: '{first}-{last} of {total}',
  screenSearch: 'search "{text}": {shown} of {all} lines',
  screenFollowing: 'following',
  screenPaused: 'paused, {n} new {n|line|lines}',
  screenMarker: ' ── old sessions above · this one below ',
  // The box of a line of the log and of a target.
  boxStatus: 'status',
  boxReason: 'reason',
  boxDescription: 'description',
  boxAllowed: 'allowed',
  boxCommand: 'command',
  boxRule: 'rule',
  boxReview: 'review',
  boxSize: 'size',
  boxExit: 'exit {code}',
  boxApproved: 'approved',
  boxNotOpened: 'not opened',
  boxAllow: 'allow:',
  boxBlock: 'block:',
  boxNone: 'none',
  boxLineGone: 'this line is no longer kept',
  // The box of the key ?.
  moreHistory: 'history',
  moreHistoryWhat: 'old sessions',
  moreAgent: 'agent',
  moreAgentWhat: 'connect an agent',
  moreReconnect: 'reconnect',
  moreReconnectWhat: 'the selected target',
  moreSecret: 'secret',
  moreSecretWhat: 'type the missing secret',
  // The box of the key a.
  connectNoWeb: 'none; start with --view',
  connectWebStopped: 'stopped',
  connectExpose: 'ksproxy expose {serves} --listen HOST:PORT',
  connectSecondTerminal: 'in a second terminal',
  // The bottom line: questions, hints and what a key answers.
  screenStopAsk: 'stop ksproxy and close every target? y/n',
  screenReconnectAsk: '{name} is up: reconnect? y/n',
  screenSecretAsk: '{name} (typed hidden): ',
  screenSearchHint: 'text to search, or #id to go to a call',
  screenNoLineId: 'no line id starts with "{id}"',
  screenNoOldLines: 'no old lines in the log',
  screenNoReconnect: 'this target cannot be reconnected now',
  screenNoChange: 'this target cannot be changed now',
  screenReconnectFailed: 'the reconnect failed',
  screenNothingChanged: 'nothing changed',
  screenRemembered: 'remembered {name}',
  // Rows that the screen itself adds to the log.
  screenWaiting: 'waiting for the passphrase of the store',
  screenSshLine: 'ssh: {line}',
});

// The titles of the boxes and the headings in them: they may start with a capital letter.
export const SCREEN_LABELS = Object.freeze({
  titleLine: 'line',
  titleMore: 'more',
  titleConnect: 'Connect an agent',
  connectWebPage: 'Web page:',
  connectThisMachine: 'This machine:',
  connectOtherMachines: 'Other machines:',
});
