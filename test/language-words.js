// The words of docs/LANGUAGE.md as test/language.test.js holds them: what a sentence of ksproxy must not say, what is
// never checked, and the exceptions. A new exception needs its reason here and a sentence in the test that needs it.

// Never checked: real responses and codes are not sentences of ksproxy. These parts are taken out of every text.
export const FROZEN = Object.freeze([
  {
    pattern: /\b(OPENING|UP|DOWN|SKIPPED|WARN|REVIEW|REOPEN|STARTED|READY|EXPOSED|CLOSING|CLOSED|DENIED|ERROR|TIMEOUT|OK|FAIL)\b/g,
    reason: 'the status words of the log, in capitals',
  },
  { pattern: /(?<![\w-])--[a-z][\w-]*/g, reason: 'a flag of a command' },
  { pattern: /\b[a-z0-9]+(_[a-z0-9]+)+\b/g, reason: 'the name of an event, a tool or an argument' },
  { pattern: /\bexit (\$\{\}|-?\d+)|\bHTTP (\$\{\}|\d{3})|\bE[A-Z]{3,}\b/g, reason: 'an exit code, an HTTP code or a system code' },
]);

// A word that is allowed in a named context. It is taken out of a text before the words are looked for.
export const ALLOWED = Object.freeze([
  {
    id: 'place',
    pattern: /\bat the (very )?end\b|\bat its ends\b|\b(starts or )?ends? (with|in|a)\b|\bend of (the |a )?(input|batch|line|stream)\b|\bend part\b|\bline end\b|\bend with\b|\b(its|the) end\b/gi,
    reason: '"end" as a place in a text, a line or a stream, which closes and stops nothing',
  },
  { id: 'endKey', pattern: /\bEnd\b(?=\s|$|,)/g, reason: 'the name of a key of the keyboard' },
  { id: 'ruleEnding', pattern: /\b(a|an|the|no|each) ending\b|\bendings\b|\bending \+\S+/gi, reason: 'the part of a rule after its words, such as +body' },
  {
    id: 'otherSettings',
    pattern: /\bclient configuration( file)?\b|\bconfiguration folder\b|\b(cluster|secure|query|ssh) settings\b/gi,
    reason: 'the settings of another program, and the folder of ksproxy by its name',
  },
  { id: 'clientWords', pattern: /\b(EXIT|QUIT|KILL|CANCEL|DROP)\b/g, reason: 'words of a database client or of SQL' },
  { id: 'tlsValue', pattern: /"require"/g, reason: 'a value of the field "tls"' },
  { id: 'browserPolicy', pattern: /\brequire-[\w-]+/g, reason: 'a word of a policy that a browser reads' },
]);

// A whole file whose strings are a program for another tool.
export const CODE_FILES = Object.freeze([
  { file: 'src/kinds/mongodb/script.js', reason: 'the script that mongosh runs' },
]);

// One piece of program text in a file that also holds words.
export const CODE_TEXTS = Object.freeze([
  { pattern: /^to_char\(|^case when /, reason: 'SQL that an Oracle database runs' },
  { pattern: /\bkill -KILL\b/, reason: 'a line of a shell script' },
]);

// The words and forms not to use. use is what the failure tells the writer.
export const BANNED = Object.freeze([
  { id: 'refused', pattern: /\b(not allowed|never allowed|not permitted|denied|rejected|rejects|forbidden|blocked|blocks)\b/i, use: 'refused' },
  { id: 'end', pattern: /(?<![\w-])(end|ends|ended|ending)(?![\w-])/i, use: 'closed or stopped, not "end"' },
  { id: 'stopped', pattern: /\b(quit|quits|kill|killed|terminate[sd]?|shut(ting)? down)\b/i, use: 'stopped' },
  { id: 'target', pattern: /\bendpoints?\b/i, use: 'target' },
  { id: 'inventory', pattern: /\b(config|configuration|settings)\b/i, use: 'inventory, for the file of ksproxy' },
  { id: 'allowlist', pattern: /\ballow list\b|\bwhitelist/i, use: 'allowlist' },
  { id: 'folder', pattern: /\b(directory|directories|dir)\b/i, use: 'folder' },
  { id: 'answer', pattern: /\b(reply|replies|response|responses)\b/i, use: 'answer' },
  { id: 'agent', pattern: /\bassistant\b/i, use: 'agent' },
  { id: 'reviewer', pattern: /\bmodel (refused|approved|only)\b|^model$/i, use: 'reviewer' },
  { id: 'user', pattern: /\bthe owner\b/i, use: '"you", or "the user" to the agent' },
  { id: 'cannot', pattern: /\bunable to\b|\bfailed to\b/i, use: 'cannot or could not' },
  { id: 'notFound', pattern: /\bno such\b/i, use: 'not found' },
  { id: 'needs', pattern: /\b(is|are) needed\b|\brequires?\b/i, use: 'needs or must' },
  { id: 'timedOut', pattern: /\btook longer than\b|\bdid not finish within\b|\banswered? in time\b|\banswer [\w ]*in time\b/i, use: '"timed out after"' },
  { id: 'cut', pattern: /\bwas left out\b|\btruncated\b|\bshortened\b/i, use: 'cut' },
  { id: 'noAnswer', pattern: /\bis not answering\b|\bnot reachable\b|\bunreachable\b/i, use: '"does not answer"' },
  { id: 'variable', pattern: /\benv var\b/i, use: 'variable' },
  { id: 'plural', pattern: /\w\((s|es)\)/, use: 'the singular or the plural, without "(s)"' },
  { id: 'warning', pattern: /^WARNING:/, use: 'WARN' },
  { id: 'contraction', pattern: /\b(can't|don't|isn't|doesn't|won't|didn't|couldn't)\b/i, use: 'the full words' },
]);
