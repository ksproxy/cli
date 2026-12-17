// The parts of a rule, for the Rules panel: the text of a rule split as the rules are read (docs/RULES.md, Rule tokens), each
// part with a class. A rule that starts with regex( and ends with ) is one part, regex. Otherwise the words are split on
// spaces: * is wild (one argument), ... as the last word is rest (all the others), and every other word, \* (a literal star)
// included, is plain. Pure: text in, a list of { text, kind } out; nothing of the text is changed but the space between words.

const REGEX = /^regex\(.*\)$/s;

export function ruleParts(rule) {
  const text = rule.trim();
  if (REGEX.test(text)) return [{ text, kind: 'regex' }];
  const words = text.split(/\s+/).filter((word) => word !== '');
  return words.map((word, i) => {
    if (word === '*') return { text: word, kind: 'wild' };
    if (word === '...' && i === words.length - 1) return { text: word, kind: 'rest' };
    return { text: word, kind: 'plain' };
  });
}
