import { TOO_SLOW_SHORT } from '../src/rules/allowlist.js';

// A regex rule must match within 100 ms (MATCH_TIME_MS of src/rules/allowlist.js), and a busy machine can hold even a quick
// pattern past that. The decision then says so: TOO_SLOW_SHORT, or for a block rule a block that counts the rule as
// matching. steady decides again, up to TRIES times in all, while that is the answer, and gives the last one. No test
// takes that answer as the one it expects: a test that expects another answer still fails when the machine stays that
// busy.
const TRIES = 5;
const SLOW_BLOCK = /(?:took longer than 100 ms|timed out after 100 milliseconds) on (?:this command|the argument .+), so it counts as matching/;

export function tooSlow(decision) {
  if (decision === null || typeof decision !== 'object') return false;
  return decision.short === TOO_SLOW_SHORT || (decision.blocked === true && SLOW_BLOCK.test(decision.reason));
}

export function steady(decideOnce) {
  let decision = decideOnce();
  for (let tried = 1; tried < TRIES && tooSlow(decision); tried += 1) decision = decideOnce();
  return decision;
}
