// The errors and warnings of the rules of an inventory, said when the file is loaded. A text is printed by sayText of
// src/texts/say.js, never written at the call. The forms are those of docs/LANGUAGE.md. A rule that a text shows is as
// the owner wrote it. The kinds sort their warnings by the start block[ or allow[ of ruleAt, and cassandra looks for
// ruleNeverAllows behind it. A brace that a text shows is {open} or {close} (BRACES of src/texts/values.js).

export const RULE_TEXTS = Object.freeze({
  // The frames: a rule by its list and index, a warning of one named argument of an mcp rule, a rule that never allows
  // and one that never refuses.
  ruleAt: '{list}[{i}]: {text}',
  ruleArgumentAt: '{list}[{i}].arguments.{name}: {text}',
  ruleNever: '{never}: {reason}',
  ruleNeverAllows: 'this rule never allows anything',
  ruleNeverRefuses: 'this rule never refuses anything: {reason}',

  // The shape of a list and of a rule.
  ruleList: '{where}: {list}: must be a list of rules',
  ruleListOrAny: '{where}: allow: must be "any" or a list of rules',
  ruleLocalProgram: 'a local rule must start with the program name',
  ruleNotString: 'a rule must be a string',
  ruleEmpty: 'rule is empty',
  ruleRestLast: '"..." must be the last word of the rule: {rule}',
  ruleRegexWhole: 'regex(...) must be the whole {what}',
  ruleRegexEmpty: 'the regex pattern is empty',
  ruleRegexBad: 'regex does not compile: {why}',
  ruleCaseGroup: 'Node.js {version} can miss a match of a group with the flag i, such as (?i:drop): use Node.js 26 or the ksproxy program file, or write both letters, such as [Dd][Rr][Oo][Pp]',
  ruleSlow: 'this pattern can be very slow on some inputs',

  // A rule that a block rule makes dead, or that holds a control character.
  ruleRefusedByBlock: 'block[{j}] refuses every {what} it matches',
  ruleControl: 'it holds a control character, and a command with a control character is refused',

  // A field of the target that the rule needs.
  ruleWritesOn: 'set "writes": true on the target',
  ruleJoinsOn: 'set "joins": true on the target',
  ruleReadOnlyOff: 'set "readOnly": false on the target',
  ruleSetField: 'set "{field}" on the target',

  // ssh and command: a regex rule that writes what no command holds.
  patStartSpace: 'this pattern starts with a space, which never matches: the words of a command never start with a space',
  patEndSpace: 'this pattern ends with a space, which never matches: the words of a command never end with a space',
  patTwoSpaces: 'this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces',
  patTab: 'this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces',
  patLineBreak: 'this pattern writes a line break, which never matches: the words of a command hold no line break',
  patOverLimit: ' (a command whose words joined are over {max} characters is refused by every regex rule anyway)',
  sshJumpsRegex: 'a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it',
  initList: 'init: must be a list of 1 to {max} commands, for example ["sudo su"]',
  initCommand: 'init[{j}]: must be a command, for example "sudo su"',
  initLater: 'init[{j}]: only the first entry may open a shell or change the user; {word} is refused in a later entry',

  // redis.
  redisCase: 'this pattern writes the command name or the subcommand in small letters, but a regex rule sees them in capitals, so it never matches',
  redisSmallName: 'this pattern writes "{word}", a command name, in small letters: a regex rule sees the command name in capitals ({upper}), so this matches {word} only as another word, such as a key',
  redisStarPrefix: 'the star in "{star}" is a plain character here, so this rule matches only the word {star}; write a regex(...) rule for every word that starts with {prefix}',
  redisStarPattern: 'the star in "{star}" is a plain character here, so this rule matches only the word {star}; write a regex(...) rule for a pattern',
  redisUnread: 'ksproxy could not read the answer to {what}',

  // kafka.
  kafkaFirstWord: 'the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit',
  kafkaValue: 'write the value of "{option}" in the rule',
  kafkaEveryValue: 'write every value of "{option}" in the rule',
  kafkaNotProgram: 'the first word of a kafka command is the client name without "kafka-", such as topics',
  kafkaOnlyProgram: 'this rule only sees a command that starts with "{first}", which would run the client {client}: {why}',
  kafkaNeverFirst: 'this rule never refuses a command that runs: its first word "{first}" is not a client name (a client name is small letters, digits and "-", and starts with a letter or a digit)',

  // mongodb.
  mongoMisspelt: 'an ending is written +key:NAME, not {word}',
  mongoExample: 'for example "aggregate orders +key:$out"',
  mongoAfterWords: 'an ending +key:NAME must come after the words of the rule, {example}',
  mongoKeyName: 'an ending +key:NAME needs a field name, {example}',
  mongoJoinStage: 'the stage {stage} is opened by the field "joins": true of the target, not by an ending +key:NAME',
  mongoEndingName: 'the NAME of an ending +key:NAME must be one of {names}, written exactly; not {name}',
  mongoEndingTwice: 'the ending +key:{name} is written twice; write each +key:NAME once',
  mongoBlockEnding: 'a block rule takes no ending: it refuses the command whatever comes with it',
  mongoKeyLook: 'this pattern looks for +key, which is part of a rule and never of the words of a command; the part that looks for +key: matches only a collection whose name holds it',
  mongoDeadEnding: 'the ending +key:{name} never allows anything: {reason}',

  // The kinds on the http engine.
  httpRuleForm: 'a rule is a method and a path, for example {example}, and may end in +body to allow a JSON body{more}',
  httpFormQuery: ' and +query:NAME to name a query name',
  httpFormKeyQuery: ', +key:NAME to name a field of the body and +query:NAME to name a query name',
  httpNoBodyKey: '{word} target refuses no field of the body, so a rule takes no +key:',
  httpScriptKeys: 'a rule may name a field of the body that holds script in any letter case, or remove_index, runtime, runtime_mappings, search_pipeline or wrapper',
  httpBodyTwice: '+body is given twice',
  httpNotEnding: '"{word}" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most {max} characters',
  httpKeyNeedsBody: 'a rule with +key:NAME must also end in +body, as the field is in the body',
  httpConnect: 'the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its answer',
  httpLostKey: '+key:{name} names nothing that is refused here: {keys}',
  httpLostQuery: '+query:{name} names nothing that is refused here: a rule may name the query names {names}, in any letter case',
  httpBlockForm: 'a block rule is a method and a path, for example {example}, with no ending',
  httpBlockEnding: 'a block rule takes no ending: it refuses the request whatever comes with it',
  httpEndingLook: 'this pattern looks for +key: or +query:, which are part of a rule and never of the words of a request; it matches only a path segment that holds it',
  httpDeadStart: 'this pattern never matches: the words of a request are the method in capital letters, then each path segment with its leading "/"',
  httpSlashPiece: 'this pattern writes "{piece}": a path is matched one segment at a time, each with its "/", with a space between them; write "/{split}"',
  httpTwoSpaces: 'this pattern writes two spaces in a row, which never match: the words of a request are joined by single spaces',
  httpPlusBody: 'this pattern writes " +body" with a plain "+", which repeats the space: write " \\+body"',
  httpNoSlash: 'this pattern writes "{written}" with no "/" after the space, which never matches: after the method, every word of a request starts with "/" or is +body',
  httpVhostSlash: 'this pattern writes "{encoded}", which never matches: the reader gives the default virtual host as the word "/%2F", in capitals, and refuses every other encoded "/"',
  httpEncodedSlash: 'this pattern writes "{encoded}", which never matches: the reader refuses an encoded "/" in a path',
  httpPathRefused: 'every request with this path is refused before any rule: {why}',

  // The SQL kinds.
  sqlStar: '"*" matches one value here (a number or a quoted string); write \\* for the SQL star',
  sqlNameHole: '"*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule',
  sqlSqliteName: 'a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]',
  sqlModuleHole: '"*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = \'users\' as a table); write each argument, or use a regex(...) rule',
  sqlWide: 'this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\\S", "\\W", "[\\s\\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{open}n,{close}"), and a "[^...]" class that does not leave out \', also match spaces and quotes, so \'.*\' can match a string and the SQL after it; write \'[^\']*\' for one quoted string',
  sqlCapitals: 'the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case',
  sqlNumberName: 'this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change',

  // The proxy lock and the block rules of kubernetes.
  kubeLockSecrets: 'this rule names "{word}", but not as a resource that a verb reads, so the proxy keeps secrets closed; if a command of this rule is meant to read secrets, write the verb and the resource first, alone between plain spaces (for example get secrets)',
  kubeLockToken: 'this rule names "create" and "token", but not as create token, so the proxy keeps tokens closed; if a command of this rule is meant to make a token, write create token first, alone between plain spaces',
  kubeLockVerb: 'this rule names "{verb}", but not as its verb, so the proxy keeps {path} closed; if "{verb}" is meant as the command, write it first, alone between plain spaces',
  kubeLockTooLong: 'this rule is too long for ksproxy to read for the proxy lock, so the proxy keeps {path} closed; if a command of this rule needs {path}, write that command in a shorter rule of its own',
  kubeBlockControl: 'this pattern needs a control character or a line break, but a call with one in an argument is refused before the block rules, so it matches nothing',
  kubeBlockKubectl: 'this rule starts with "kubectl", but the words of a call start with the verb, so it can match only a call whose first argument starts with "kubectl"; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb first, for example delete ...',
  kubeBlockCapital: 'the first word of this rule has a capital letter, but the verbs of kubectl are in small letters, so it can match only a call whose verb has one; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb in small letters, for example delete ...',
  kubeBlockFlag: 'the first word of this rule starts with "-", but the verb must come first, so it can match only a call that starts with a flag, and the gate always refuses such a call. Write the verb first, for example get ... -n shop',

  // cassandra.
  cassClient: 'a command of cqlsh is always refused',

  // mcp: the rules, and the options of a runner that runs a server.
  mcpRuleList: '{where}: {list}: must be a list of rules: a tool name, or {open}"tool": NAME, "arguments": {open}...{close}{close}',
  mcpToolName: '{where}: tool: must be a tool name of letters, digits and _ . - (at most 128 characters)',
  mcpRegexBad: 'the regex does not compile: {why}',
  pinOption: '{runner} {option} {reason}',
  pinShell: 'runs a shell command',
  pinReadsFile: 'reads its packages from a file, which ksproxy cannot check',
  pinFolder: 'runs a package from a folder, which ksproxy cannot check',
  pinPip: 'passes options to pip, which ksproxy cannot check',
  pinTerminal: 'gives the server a terminal, which breaks its messages',
  pinBackground: 'runs the server in the background, away from ksproxy',
  pinNoValue: '{runner} {option} needs a value',
  pinUnknown: 'ksproxy does not know the option {word} of {runner}; it reads every option so that nothing unpinned runs',
});
