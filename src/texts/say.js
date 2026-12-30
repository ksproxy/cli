import { CLI_LABELS, CLI_TEXTS } from './cli.js';
import { DOCTOR_TEXTS } from './doctor.js';
import { HELP_TEXTS } from './help.js';
import { INVENTORY_FIXED, INVENTORY_TEXTS } from './inventory.js';
import { KIND_TEXTS } from './kinds.js';
import { REASON_TEXTS } from './reasons.js';
import { RULE_TEXTS } from './rules.js';
import { SECRET_TEXTS } from './secrets.js';
import { SCREEN_LABELS, SCREEN_TEXTS } from './screen.js';
import { SERVICE_TEXTS } from './services.js';
import { SHARED_TEXTS } from './shared.js';
import { FIXED_TEXTS, STATUS_TEXTS } from './status.js';
import { VALIDATE_TEXTS } from './validate.js';
import { VALUE_TEXTS } from './values.js';

// Prints a text of the lists in src/texts/. A hole is {name}; {name|one|many} gives the word for one or for many, by the
// value of name. A missing or an extra value is a mistake of the caller and throws, so that no line is printed half.

const HOLE = /\{([a-zA-Z]+)(?:\|([^|{}]*)\|([^|{}]*))?\}/g;
export const TEXTS = Object.freeze({
  ...STATUS_TEXTS, ...FIXED_TEXTS, ...SCREEN_TEXTS, ...SCREEN_LABELS, ...DOCTOR_TEXTS, ...VALIDATE_TEXTS, ...HELP_TEXTS,
  ...CLI_TEXTS, ...CLI_LABELS, ...INVENTORY_FIXED, ...INVENTORY_TEXTS, ...VALUE_TEXTS,
  ...RULE_TEXTS, ...SHARED_TEXTS, ...REASON_TEXTS, ...KIND_TEXTS, ...SERVICE_TEXTS, ...SECRET_TEXTS,
});

export function sayText(name, values = {}) {
  if (!Object.hasOwn(TEXTS, name)) throw new Error(`no text is named ${name}`);
  const used = new Set();
  const out = TEXTS[name].replace(HOLE, (hole, key, one, many) => {
    if (!Object.hasOwn(values, key)) throw new Error(`the text ${name} needs a value for ${key}`);
    used.add(key);
    if (one === undefined) return String(values[key]);
    return Number(values[key]) === 1 ? one : many;
  });
  const extra = Object.keys(values).find((key) => !used.has(key));
  if (extra !== undefined) throw new Error(`the text ${name} has no hole ${extra}`);
  return out;
}
