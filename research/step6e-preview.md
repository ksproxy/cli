# Step 6e preview: the reasons of secret sources and of the store

Preview only. Nothing is built. Base: main at 29fbeca4. Counts come from reading the code and from searches, not from
a build.

## A. What 6e holds, and the line with other steps

In 6e: the text that says **why a secret could not be had**, where ksproxy makes it, and the line that tells how to
replace a secret that a server refused.

| file | in 6e | state today |
|---|---|---|
| secrets/secret-sources.js | usable, fromFile, fromStore, the "not set" and "not remembered" texts, the question's text | written at the call |
| secrets/secret-command.js | UNUSABLE_VALUE, runSecretCommand | written at the call |
| secrets/secret-file.js | the private files, kubeconfigProblem, checkKubeconfig, fetchPrivate | written at the call |
| secrets/vault.js | the ten VaultError texts | written at the call |
| kinds/ssh/password-login.js | wayOutOf, notNeeded, keyAloneText | written at the call |
| kinds/ssh/askpass.js | sshPasswordProblem, "is not set" | written at the call |
| secrets/vault-access.js, secrets/secrets-cli.js | nothing left | done in 6a-2 |
| secrets/keychain.js | nothing: it makes no text | |
| secrets/credentials.js | nothing: its words fill holes of 6c refusals, or are JSON to copy | done in 6c |

Not in 6e:

- **Step 7:** a refusal of a call. **Step 8:** texts for the agent.
- **The words of each kind** (a later step): kinds/ssh/login-texts.js ("the server refused NAME", "after it got
  NAME"), and the login of an mcp server (kinds/mcp/login.js).
- **Frames already done:** `SKIPPED`, `WARN`, "review is off: …", the store's own "locked" texts, "wrong passphrase",
  "not a terminal". These are in src/texts/ since 6a.
- Programmer errors ("runSecretCommand needs env", "no private file for the key X").

## B. Texts that would change

| # | file | today | after | rule | seen by |
|---|---|---|---|---|---|
| 1 | secret-command.js | `NAME: the command took too long` | `NAME: the command timed out after N seconds` | "timed out after" (line 103) | person, log, web page (Logs) |
| 2 | secret-command.js | `NAME: the command failed (its output did not end)` | `NAME: the command failed (its output was not closed)` | "closed", not "end" | the same |
| 3 | secret-file.js | `NAME: kubectl took too long, so the kubeconfig was not checked` | `NAME: kubectl timed out after N seconds, so the kubeconfig was not checked` | line 103 | the same |
| 4 | secret-file.js | `NAME: not written, since the run is ending` | `NAME: not written, since ksproxy is stopping` | "stopped", not "end"; "run" is for a command | person, log |
| 5 | secret-file.js (two places) | `NAME: the private file cannot be written (CODE)` | `NAME: could not write the private file (CODE)` | could not: this try | person, log, web page |
| 6 | texts/cli.js (`secretFileNotRead`) | `the file could not be read (CODE)` | `could not read the file (CODE)` | one thing, one text (as a file source says it) | person (`secrets set --from-file`) |
| 7 | password-login.js (file) | `the password came from its file in "credentials": change the file and start again` | `... "credentials"; change the file and start again` | `;` before a fix | person |
| 8 | password-login.js (bash) | `... its bash source in "credentials": change what it gives and start again` | `... "credentials"; change what it gives and start again` | `;` | person |
| 9 | password-login.js (variable) | `NAME came from the variable NAME: change it and start again` | `NAME came from the variable NAME; change it and start again` | `;` | person |
| 10 | password-login.js (command) | `NAME came from its command in "secrets": change what the command gives and start again` | the same with `;` | `;` | person |
| 11 | password-login.js (store) | `to replace NAME, run: ksproxy secrets set NAME` | `to replace NAME, run ksproxy secrets set NAME` | the hint form (line 169) | person |

Eleven entries get new words. About 42 more move with the same words to one new file, `src/texts/secrets.js`. Among
them: "is empty", "holds more than 64 KiB, a NUL character or text that is not UTF-8", "is not set", the command's
"could not start", "signal S", "exit code N", "printed nothing", the four "is a relative path" and five "current
context" texts of a kubeconfig, and the ten texts of the store's files.

One thing, one text also: "NAME: could not read the remembered value; replace it with ksproxy secrets set NAME" is
written twice (secret-sources.js and `storeValueUnreadableReplace`). After 6e there is one entry; no word changes.

Per file (entries):

| file | move and reword | move unchanged | stays (fixed) |
|---|---|---|---|
| secret-sources.js | 0 | 9 | the hidden question's words |
| secret-command.js | 2 | 6 | 1 programmer error |
| secret-file.js | 3 | 14 | `[secret NAME]`, 2 programmer errors |
| vault.js | 0 | 10 | 2 crypto labels |
| password-login.js | 5 | 2 | |
| askpass.js | 0 | 1 | the question's "(hidden)", the shell script |
| texts/cli.js | 1 | - | |
| credentials.js, keychain.js | 0 | 0 | all |

## C. Fixed, never changed

- What another program returns: an OS error, the keychain tool, kubectl, a command's output and errors.
- errno codes (`ENOENT`, `EACCES`), signal names, exit codes.
- The hidden prompts and passphrase questions; `remembered NAME, …`; `secret NAME, …, remembered …`.
- `chmod` / `chown` commands; `[secret NAME]`; the JSON shown as the new form of an old field.
- JSON log field names and codes. The name of a secret stays bare.

## D. Who reads these texts as data

| reader | what it matches | what 6e does |
|---|---|---|
| notSetName (secret-sources.js), used by web/tally.js, start/screen/index.js (which key to type) and ports/portforward.js hideRoute | `secrets X is not set; run ksproxy secrets set X( --from-file PATH)?`, `env X is not set`, `X is not set`, after `credentials.KEY: `, `env[..]: ` or `; the key alone was tried: ` | the words stay byte for byte (it also reads old logs); a test ties each entry to it |
| web/tally.js | the start `review is off: ` | not touched |
| vault-access.js | `err.message === UNREADABLE` | the constant comes from the entry |
| start.js | `got.error === LOCKED_NO_TERMINAL` | not touched |
| password-login.js refusedByServer | the ssh login texts, by equality, start and end | not in 6e |
| credentials.js | the property `notAName`, then the start of the message | a property and a 6c text; not touched |
| e2e | `env E2E_UNSET_PASSWORD is not set` | unchanged words |

The web page's secrets screen uses words of src/web/page/words.js only; none changes. Its Logs screen shows the log
messages, so rows 1 to 5 show there. The doctor and validate rows show `{label}: {reason}`. The agent: src/server
takes no reason from these files; the build proves that agent answers are the same on both trees.

**Values.** Holes of the reworded texts: NAME (a name of a secret or a variable, checked by the inventory rules, or
`credentials.KEY (secret NAME)`: never a path or a bash line), CODE (an errno code of Node), N (a time limit that
ksproxy sets: 120 and 30 seconds). None can hold a value: no hole is filled from the output of a command, the content of a file or the
store. Rows 7 and 8 have no hole. The moved texts add: a signal name, an exit code, a list index, a field name from a
fixed list.

## E. Designed pages and design system

**None.** A search of `design/` for the old words of B finds nothing. The Secrets page shows words of words.js, and the
terminal pages show no such reason. No file of `design/` changes.

## F. Counts and cost

- Known list: 146 -> 144 (the two entries of rows 2 and 4).
- NOT_IN_THE_LIST: 14 -> 14.
- SURFACE: password-login.js can join. secret-command.js, secret-file.js, secret-sources.js and vault.js keep
  programmer errors or code words, which would raise the ceiling of 14; so they do not join.
- Cost: one new file, 6 source files, about 11 test files,
  4 documents (LOGIC, RULES, SECRETS, WEB-PAGE), CHANGELOG. Proof as in 6d: a golden file made from main, each entry mutated, and both trees run
  through validate, doctor, start, list and reconnect with every way a secret can fail. Smaller than 6d.

## G. Questions (my pick first)

1. ssh login-texts.js and the mcp login: **leave them for the step of the kind words**, or add them to 6e?
2. Row 4: **"ksproxy is stopping"**, or "the session is closing" (not true for `doctor` and `portforward`)?
3. Rows 1 and 3 add the number of seconds: **add it** (the fixed form says "timed out after N seconds"), or write
   "timed out" alone?
4. SURFACE: **leave four files out**, or let programmer errors stand in a second list that the ceiling does not count?
