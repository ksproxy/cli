// Random questions of ssh for askpass.js, with the answers of the Node version.
//
//   node make-questions.mjs OUT.jsonl.gz SEED COUNT
import { PASSWORD_RE, questionText } from '../../../../../src/kinds/ssh/askpass.js';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', count = '4000'] = process.argv.slice(2);
const { chance, pick, some } = seeded(seed);

const BRACKETS = ['(a@b) ', '(root@web1) ', '(a@@b) ', '(@b) ', '(a@) ', '(a b@c) ', '(a@b)', '((a@b) ', '(a@b)) ', '(a@b)\t', '(@) ', '() '];
const OWNERS = ["a@b's ", "root@web1's ", "@b's ", "a@'s ", "a@b'S ", "a@b's\t", "a@b's  ", "a b@c's ", "a@b' ", "(a@b)'s ", "@@@'s ", "a@b's's ", "é@ü's ", "a@b\u00a0's "];
const WORDS = ['password', 'Password', 'PASSWORD', 'passWord', 'pa\u017f\u017fword', 'passwort', 'Password ', ' password', 'my password', 'passwords'];
const FOR = [' for x', ' for a@b', ' FOR root@web1', ' for ', ' for  x', ' for a b', ' for :', ' for x:', ' for\tx', 'for x', ' for x\u00a0'];
const ENDS = [':', ': ', '', ':  ', '::', ': \n', ':\n', ':\t', ' :', ': x', ':\u00a0'];
const PIECES = ['\r\n', '\r', '\n', '\n\n', 'x', ' ', '\t', '\u001b[2J', '\u202e', '\u0000', 'é', '😀', 'y'.repeat(199), 'y'.repeat(200), 'z'.repeat(201), '\u0085', '\ufeff', '(yes/no)? '];
const lines = [];
for (let i = 0; i < Number(count); i += 1) {
  const prompt = chance(0.6)
    ? (chance(0.35) ? pick(BRACKETS) : '') + (chance(0.35) ? pick(OWNERS) : '') + pick(chance(0.7) ? WORDS.slice(0, 4) : WORDS) + (chance(0.35) ? pick(FOR) : '') + pick(chance(0.7) ? ENDS.slice(0, 2) : ENDS)
    : some(PIECES, 6).join('');
  const target = pick(['web1', 'web1', 'we\u001bb1', '', 'a\nb', 'x ']);
  const jump = chance(0.3);
  lines.push({ prompt, target, jump, password: PASSWORD_RE.test(prompt), shown: questionText(target, prompt, { jump }) });
}
write(out, lines);
