// The texts of an ssh login with a saved password (src/kinds/ssh/askpass.js), apart so that src/kinds/ssh/master.js
// can use them: askpass.js imports src/log/audit.js, which imports the kinds.

import { sayText } from '../../texts/say.js';

// How a login ends. The texts with the name of the secret are made by refusedText and afterItGotText.
export const NOT_ANSWERED = 'the question of ssh was not answered';
export const CANNOT_SHOW = 'ssh asked a question that ksproxy cannot show';
export const HELPER_NO_ANSWER = sayText('svcHelperNoAnswer');
export const NO_TERMINAL = 'ssh asked a question, and ksproxy start has no terminal';
export const RECONNECT_CANNOT = 'ssh asked a question that a reconnect cannot answer';

export const refusedText = (name) => `the server refused ${name}`;

// For openMaster: ssh failed after this login gave it the value.
export const afterItGotText = (code, name) => `ssh exited with code ${code} after it got ${name}; if the server refused it, replace it`;

// The text of a login whose ssh exited with code: the login's own error first, then the value it gave, then the code.
export function endText(result, name, code) {
  if (result.error !== null) return result.error;
  if (result.given) return afterItGotText(code, name);
  return `ssh exited with code ${code}`;
}
