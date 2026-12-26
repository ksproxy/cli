// The texts of ksproxy validate: its rows and its last line. A text is printed by sayText of src/texts/say.js, never
// written at the call. The forms are those of docs/LANGUAGE.md. The last line starts as that of doctor does, in
// FIXED_TEXTS of src/texts/status.js.

export const VALIDATE_TEXTS = Object.freeze({
  // The columns of a row, as a pattern of the log: each hole is filled with itself.
  validateColumns: '{kind}  {name}  {status}  {command}',
  sourceNotRun: '{label}: {what}, not run (start and doctor run it)',
  sourceNotRead: '{label}: file, not checked (start and doctor read it)',
  sourceCommand: 'command {name}',
  valueFromVariable: 'env {name}, set',
  valueRemembered: 'secret {name}, remembered',
  valuePlain: '{label}: plain',
  bashNotFound: '{label}: bash: not found on PATH',
  checkedAtStart: '; its content is checked at start',
  noCredentials: 'no credentials',
  reviewerName: 'reviewer {name}',
  loadedCounts: 'loaded, {targets} {targets|target|targets}',
  loadedReviewers: ', {reviewers} {reviewers|reviewer|reviewers}',
  warningCount: ', {warnings} {warnings|warning|warnings}',
});
