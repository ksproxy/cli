// The words of docs/LANGUAGE.md as test/language.test.js holds them: what a sentence of ksproxy must not say, what is
// never checked, and the exceptions. A new exception needs its reason here and a sentence in the test that needs it.

// Never checked: real responses and codes are not sentences of ksproxy. These parts are taken out of every text.
export const FROZEN = Object.freeze([
  {
    pattern: /\b(NOT ON THE ALLOWLIST|OPENING|UP|DOWN|SKIPPED|WARN|REVIEW|REOPEN|STARTED|READY|EXPOSED|CLOSING|CLOSED|OPEN|LIST|DENIED|ERROR|TIMEOUT|OK|FAIL|REFUSED|ALLOWED)\b/g,
    reason: 'the status words of the log, of ksproxy check and of a call, in capitals',
  },
  { pattern: /(?<![\w-])--[a-z][\w-]*/g, reason: 'a flag of a command' },
  { pattern: /\b[a-z0-9]+(_[a-z0-9]+)+\b/g, reason: 'the name of an event, a tool or an argument' },
  {
    pattern: /\bexit (\$\{\}|-?\d+)|\bHTTP (\$\{\}|\d{3})|\bE(ADDRINUSE|ADDRNOTAVAIL|AFNOSUPPORT|NOENT|NOTDIR|ACCES|PERM|ROFS|EXIST|SRCH|LOOP|CONNREFUSED|CONNRESET|TIMEDOUT|HOSTUNREACH|NETUNREACH|PIPE)\b|\bERR_[A-Z0-9_]+\b/g,
    reason: 'an exit code, an HTTP code or a system code',
  },
  { pattern: /(?<=\bok, (\$\{\}|\d+|\{failed\}) failed, )(\$\{\}|\d+|\{denied\}) denied$/g, reason: 'the count of the DENIED calls in the summary line of a session' },
]);

// Lines that scripts wait for, as they were before docs/LANGUAGE.md. Only the whole line is left out.
export const FIXED_LINES = Object.freeze([
  {
    text: 'Web page: {address}   (only on this machine, ends with this start)',
    reason: 'scripts read the address of the page from this line',
  },
]);

// Entries that name the settings of ssh, which ssh calls so. Only that whole text in that file is left out.
export const SSH_SETTING_ENTRIES = Object.freeze([
  {
    file: 'src/texts/values.js',
    text: '{where}: must be a list of 1 to {max} ssh settings, each "Key=Value"',
    reason: 'what ssh takes after -o is a setting of ssh',
  },
  {
    file: 'src/texts/values.js',
    text: 'option {flag} is not supported; the supported options are {supported}, each followed by its value as a separate word; for other ssh settings use -o Key=Value',
    reason: 'what ssh takes after -o is a setting of ssh',
  },
]);

// Error texts of the HTTP API of the web page: what a program receives, so they stay byte for byte. The page never shows
// them. Only that text in that file is left out.
export const FIXED_ERRORS = Object.freeze([
  { file: 'src/web/server.js', text: 'not allowed', reason: 'the error of an answer 403 of the web server, which a program receives' },
  { file: 'src/rules/rule-tester.js', text: 'no such target in this start', reason: 'the same error of the rule test as the web API gives, which a running start answers' },
  { file: 'src/web/tester-route.js', text: 'no such target in this start', reason: 'the error of an answer 404 of the rule test, which a program receives' },
]);

// A word that is allowed in a named context. It is taken out of a text before the words are looked for.
export const ALLOWED = Object.freeze([
  {
    id: 'place',
    pattern: new RegExp([
      'at the (very )?end\\b', 'at its ends\\b', '(starts or )?ends? with (?=a space|a slash|APPLY\\b|["\'`])',
      'ends? in (?=[`"\'+]|CRLF\\b)', 'path [\\w ]*that ends in\\b',
      'end of (the |a |each )?(input|batch|line|stream)\\b', 'ends the name\\b', 'its end is not shown\\b', 'end part\\b', 'line end\\b', 'ends a statement\\b',
    ].map((one) => `\\b${one}`).join('|'), 'g'),
    reason: '"end" as a place in a text, a line, a path or a stream, which closes and stops nothing',
  },
  {
    id: 'ruleEnding',
    pattern: /\b(takes no|with no) ending\b|\ban ending(?=, such as| is written)|\bending of a rule\b|\bending \+\S+/g,
    reason: 'the part of a rule after its words, such as +body, as the texts of the rules name it',
  },
  { id: 'shellKill', pattern: /\bkill -KILL "\$PPID"/g, reason: 'a command in a shell script that ksproxy writes' },
  { id: 'kubeconfigKind', pattern: /\bkind: Config\b/g, reason: 'a line of a kubeconfig file' },
  { id: 'configPath', pattern: /(?<=auth-provider\.)config\b/g, reason: 'the path of a field in a kubeconfig file' },
  { id: 'quotedSetting', pattern: /\bthe "config" command\b|\bverb "config"/g, reason: 'a word of kubectl, as it is typed' },
  {
    id: 'otherSettings',
    pattern: /\b(no|with a|(server|server address) (and|or) the) client configuration( file)?\b|\bksproxy configuration folder\b|\b(cluster|secure|query|global) settings\b|\ba configuration or a property\b/g,
    reason: 'the settings of a client, a cluster or a database, what a Kafka option names, and the folder of ksproxy that holds the inventory',
  },
  {
    id: 'codeWords',
    pattern: /\b(QUIT|KILL|DIRECTORY|CONFIG|CLIENT REPLY)\b/g,
    reason: 'words of a database client, of SQL or of redis, in capitals as written',
  },
  { id: 'pastePrompt', pattern: /\bthe address the browser ended on \(hidden\)/g, reason: 'a hidden prompt, which is a fixed line: the owner keeps it byte for byte' },
  { id: 'redisBlocking', pattern: /^blocking command$/g, reason: 'what redis calls a command that waits for data' },
  {
    id: 'quitKey',
    pattern: /(?<=\? more\s+)q quit$/g,
    reason: 'the word beside the key q on the keys bar of the screen: the owner keeps it, as q is the key of quit',
  },
]);

// A whole file whose strings are a program for another tool.
export const CODE_FILES = Object.freeze([
  { file: 'src/kinds/mongodb/script.js', reason: 'the script that mongosh runs' },
]);

// A piece of program text in a file that also holds words. The whole piece is skipped, so each starts at its first sign.
export const CODE_TEXTS = Object.freeze([
  { pattern: /^(to_char\(|case when |\(select level \+ )/, reason: 'SQL that an Oracle database runs' },
]);

// The words and forms not to use. use is what the failure tells the writer. A text is read with each run of white space
// as one space.
export const BANNED = Object.freeze([
  {
    id: 'refused',
    pattern: /\b(not allowed|never allowed|not permitted|cannot be allowed|disallow(s|ed)?|deny|denies|denied|denying|reject(s|ed|ing)?|forbid(s|den|ding)?|block(s|ed|ing))\b/i,
    use: 'refused',
  },
  { id: 'end', pattern: /(?<![\w-])(end|ends|ended|ending|endings)(?![\w-])/i, use: 'closed or stopped, not "end"' },
  { id: 'stopped', pattern: /\b(quit(s|ting)?|kill(s|ed|ing)?|terminat(e|es|ed|ing)|shut(s|ting)? down)\b/i, use: 'stopped' },
  { id: 'target', pattern: /\bendpoints?\b/i, use: 'target' },
  { id: 'inventory', pattern: /\b(config|configuration|settings)\b/i, use: 'inventory, for the file of ksproxy' },
  { id: 'allowlist', pattern: /\ballow[ -]list\b|\bwhitelist/i, use: 'allowlist' },
  { id: 'folder', pattern: /\b(sub-?)?(directory|directories)\b|(?<![\w-])dirs?(?![\w-])/i, use: 'folder' },
  { id: 'answer', pattern: /\b(repl(y|ies|ied|ying)|responses?|respond(s|ed|ing)?)\b/i, use: 'answer' },
  { id: 'agent', pattern: /\bassistant\b/i, use: 'agent' },
  { id: 'reviewer', pattern: /\bmodel (refused|approved|only)\b/i, use: 'reviewer' },
  { id: 'user', pattern: /\bthe owner\b/i, use: '"you", or "the user" to the agent' },
  { id: 'cannot', pattern: /\bunable to\b|\bfail(s|ed)? to\b/i, use: 'cannot or could not' },
  { id: 'notFound', pattern: /\bno such\b/i, use: 'not found' },
  { id: 'needs', pattern: /\b(is|are|was|were|be) (needed|required)\b|\brequires\b/i, use: 'needs or must' },
  {
    id: 'timedOut',
    pattern: /\bt(ake|akes|ook) longer than\b|\bdid not finish (within|in)\b|\banswered in time\b|\banswer [\w ${}]*in time\b/i,
    use: '"timed out after"',
  },
  { id: 'cut', pattern: /\b(was|were) left out\b|\btruncated\b|\bshortened\b/i, use: 'cut' },
  { id: 'noAnswer', pattern: /\bis not answering\b|\bnot reachable\b|\bunreachable\b/i, use: '"does not answer"' },
  { id: 'variable', pattern: /\benv vars?\b/i, use: 'variable' },
  { id: 'plural', pattern: /\w\((s|es)\)/, use: 'the singular or the plural, without "(s)"' },
  { id: 'warning', pattern: /\bwarning:/i, use: 'WARN' },
  { id: 'contraction', pattern: /\w+n['’]t\b|\b\w+['’](re|ll|ve|m|d)\b|\b(it|that|there|what|let|he|she|here|who|where|how)['’]s\b/i, use: 'the full words' },
  { id: 'pick', pattern: /\bpick(s|ed|ing)?\b/i, use: 'choose' },
  { id: 'hasTo', pattern: /\b(has|have) to\b/i, use: 'must' },
  { id: 'display', pattern: /\b[Dd]isplay(s|ed|ing)?\b/, use: 'show' },
  { id: 'redacted', pattern: /\bredacted\b/i, use: 'hidden' },
  { id: 'alive', pattern: /\balive\b/i, use: 'open or running' },
  { id: 'workspace', pattern: /\bworkspaces?\b/i, use: 'project' },
  { id: 'dash', pattern: /—/, use: '";" or ":", not a long dash' },
]);
