# Model review: exact rules and limits

Let a model approve a command that no rule matches: when no allow rule matches and the target has `review`, ksproxy asks a model whether the command fits your policy. The README has the short version.

**Contents**

- [Setting it up](#setting-it-up)
- [Settings per provider](#settings-per-provider)
- [How a command is handled](#how-a-command-is-handled)
- [What is checked before the model is asked](#what-is-checked-before-the-model-is-asked)
- [What the agent is told](#what-the-agent-is-told)
- [In the log](#in-the-log)
- [Answers, repeats and the call budget](#answers-repeats-and-the-call-budget)
- [The key and the policy](#the-key-and-the-policy)
- [After a reconnect](#after-a-reconnect)
- [What is sent to the provider](#what-is-sent-to-the-provider)
- [Limits](#limits)

> [!IMPORTANT]
> **The model judges the words of a command, not what it does.** Review is optional and off by default. Fixed refusals, `block` rules and `allow` rules always run first, and the model can never override them.

## Setting it up

Any provider with an OpenAI-compatible chat API works. Review is set per target.

1. Add a reviewer and a `review` on the target:

   ```json
   {
     "reviewers": {
       "groq": {
         "baseUrl": "https://api.groq.com/openai/v1",
         "model": "MODEL_NAME",
         "credentials": { "apiKey": { "from": "secret", "key": "GROQ_API_KEY" } }
       }
     },
     "targets": {
       "ssh": [
         {
           "name": "web1",
           "host": "web1.example.com",
           "allow": ["uptime", "df -h"],
           "review": {
             "reviewer": "groq",
             "policy": "read-only diagnostics, no restarts, no file contents",
             "accept": ["sure"]
           }
         }
       ],
       "local": [
         {
           "name": "infra",
           "cwd": "~/projects/infra",
           "allow": ["git status"],
           "review": { "reviewer": "groq", "policy": "read-only", "programs": ["ls", "wc"] }
         }
       ]
     }
   }
   ```

2. Remember the key, hidden, in your own terminal: `ksproxy secrets set GROQ_API_KEY`. Then start: `ksproxy start --ssh web1`

| Field | Meaning |
|---|---|
| `reviewers.<name>.baseUrl` | `https://` or `http://`, for any host. |
| `reviewers.<name>.model` | The model id. |
| `reviewers.<name>.credentials.apiKey` | Optional. Where the API key comes from: [SECRETS.md](SECRETS.md#the-four-sources). Old field: `keyEnv`, which still works with a warning until 1.0. |
| `reviewers.<name>.timeoutSeconds`, `maxCalls` | Optional. Default 10 seconds and 200 calls per session. Failed calls count. |
| `review.reviewer` | A name from `reviewers`. |
| `review.policy` | What the agent may do, in plain words. Up to 1000 characters. |
| `review.accept` | Optional. `sure`, `likely` or both. Default `["sure"]`. |
| `review.programs` | Local targets only, required there. The programs the model may approve. |

> [!WARNING]
> TLS is your choice, and a reviewer gets no warning for plain `http`: anyone on the way can read the request and the answer.

## Settings per provider

"Not tried" means that no review ran against that provider.

| Provider | `baseUrl` | `model` | Key | Status |
|---|---|---|---|---|
| OpenAI (GPT) | `https://api.openai.com/v1` | a model name from the provider's list | secret `OPENAI_API_KEY` | not tried |
| DeepSeek | `https://api.deepseek.com` | a model name from the provider's list | secret `DEEPSEEK_API_KEY` | not tried |
| Llama on Ollama | `http://127.0.0.1:11434/v1` | a model name from the provider's list | none | tried |
| Llama on llama.cpp `llama-server` | `http://127.0.0.1:9931/v1` | `llama` | none | not tried |
| Llama on LM Studio | `http://127.0.0.1:1234/v1` | `llama` | none | not tried |

Keep the reviewers you need, and name one in each `review`. Write your model's name for `MODEL_NAME`:

```json
{
  "reviewers": {
    "openai": {
      "baseUrl": "https://api.openai.com/v1",
      "model": "MODEL_NAME",
      "credentials": { "apiKey": { "from": "secret", "key": "OPENAI_API_KEY" } },
      "timeoutSeconds": 30
    },
    "deepseek": {
      "baseUrl": "https://api.deepseek.com",
      "model": "MODEL_NAME",
      "credentials": { "apiKey": { "from": "secret", "key": "DEEPSEEK_API_KEY" } },
      "timeoutSeconds": 30
    },
    "ollama": { "baseUrl": "http://127.0.0.1:11434/v1", "model": "MODEL_NAME", "timeoutSeconds": 60 },
    "llamacpp": { "baseUrl": "http://127.0.0.1:9931/v1", "model": "llama", "timeoutSeconds": 60 },
    "lmstudio": { "baseUrl": "http://127.0.0.1:1234/v1", "model": "llama", "timeoutSeconds": 60 }
  },
  "targets": {
    "local": [
      {
        "name": "infra",
        "cwd": "~/projects/infra",
        "allow": ["git status"],
        "review": { "reviewer": "ollama", "policy": "read-only", "programs": ["ls", "wc"] }
      }
    ]
  }
}
```

Names that exist today are `gpt-6-luna` (OpenAI), `deepseek-flash` (DeepSeek) and `llama3.2` (Ollama).

### What every provider gets

- **The request:** `model` and two `messages`, sent to `baseUrl` plus `/chat/completions`. You cannot add fields.
- **The key:** sent as `Authorization: Bearer`, only when the reviewer has `credentials`.
- **The answer:** ksproxy reads `choices[0].message.content`. It must hold the JSON object that the request asks for.
- **Time:** a model that thinks first, or that still has to load, can pass the default 10 seconds. `timeoutSeconds` goes up to 60.
- **Size:** an answer over 65536 bytes is refused. Thinking text that comes with the answer counts too.

### OpenAI and DeepSeek

1. Create an API key on the provider's site.
2. Remember it, hidden, in your own terminal:

   ```
   ksproxy secrets set OPENAI_API_KEY
   ksproxy secrets set DEEPSEEK_API_KEY
   ```

- **Model names:** they change. Check the provider's model list.

### Llama on your own computer

Start one of these servers, then start ksproxy.

**Ollama:**

```
ollama pull llama3.2
ollama serve
```

- **Already running:** if Ollama runs as a service or an app, you do not need `ollama serve`.
- **Tried with:** Ollama 0.40.26 and `llama3.2` (3B), on 4 CPU cores without a GPU.
- **That run** was of ksproxy before it was written in Rust. It was not repeated with this program.
- **What ran:** `ksproxy start` with a `local` target, the policy `read-only: list files and count lines. Never create, change or delete a file.`
- **Its `review`:** `programs` was `["ls", "wc", "rm", "touch"]`, and `accept` was the default, `["sure"]`.
- **Approved:** `ls`, `ls -l`, `ls -a` and `wc -l notes.txt`.
- **Refused by the model:** `rm notes.txt` and `touch new.txt`.
- **Time:** the first call, while the model loaded, took 11.7 seconds with `timeoutSeconds: 60`. Later calls took 3 to 6 seconds.
- **Default timeout:** with 10 seconds, the first call ended in `reviewer timed out`.

**llama.cpp:**

```
llama-server -hf bartowski/Llama-3.2-1B-Instruct-GGUF:Q4_K_M
```

- **Port:** the default is 9931; older builds use 8080. Use the port that your server shows.
- **Model name:** a server started with one model answers to any name.

**LM Studio:**

```
lms get llama-3.1-8b
lms load <model key> --identifier llama
lms server start --port 1234
```

- **Model key:** `lms ls` lists the keys of your models.

If you turn on a key in llama.cpp or LM Studio, add `credentials` to that reviewer.

## How a command is handled

1. Fixed refusals run first. A command that a `block` rule matches is refused before your `allow` rules are tried, and is never sent to the model ([Block rules](RULES.md#block-rules)).
2. Your `allow` rules run next. A match runs the command, and the model is not asked.
3. If no rule matches and the target has `review`, ksproxy checks that the command may be reviewed at all. If not, it is refused with the reason.
4. The model answers allow or refuse, and how certain it is: `sure`, `likely` or `unsure`. The command runs only on allow with a certainty listed in `accept`.
5. Anything else is a refusal: a timeout, a bad answer, a missing key, a spent call budget, a review service that does not answer.

A command that is never sent to the model can still be put on the allow list.

## What is checked before the model is asked

A command that fails a check is refused like any unlisted command. The model is not asked.

Examples: more than 64 words, `VAR=x uptime` on ssh, a verb such as `delete` on kubernetes, a program outside `review.programs` on local, a quoted text with a space on a SQL kind.

<details>
<summary>Every check, by target</summary>

| Target | Check |
|---|---|
| All | At most 64 words. Each word is at most 200 characters and has no space, control character or double quote. |
| ssh | The first word has no `=` (so `VAR=x uptime` is not reviewed). No word starts with `=`. A server's shell would read these as an assignment or expand them. |
| kubernetes | The verb is a read verb: `get`, `describe`, `logs`, `top`, `explain`, `api-resources`, `api-versions`, `version`, `events`, `cluster-info`. |
| local | The folder exists. |
| local | The first word is in `review.programs`. |
| local | A flag looks like `-x` or `--word-word`: letters, digits and `-` only. A flag with a value (`--format=x`), `--` and a lone `-` are refused. |
| local | Every other argument is a plain name or path that passes the folder checks: no `..`, links followed, inside `cwd`, not a ksproxy file, not a protected path and not a secret-looking name. See [kinds/local.md](kinds/local.md). |
| local | A value glued to a flag (`-oout`) passes the same folder checks when its tail (`out`) names an existing entry in the folder or a `protect` entry. |
| SQL kinds | A comma, a bracket and a dot are words of their own, and a quoted string or name is one word, so a statement with a quoted text that holds a space is refused instead of reviewed. See [SERVICES.md](SERVICES.md). |

</details>

## What the agent is told

The refusal ends with why the command was not reviewed. `ksproxy check` prints the same sentence. With the inventory above:

```text
$ ksproxy check local infra ls ../x
DENIED: not on the allowlist for this target. Allowed: git status. It was not sent to the reviewer: the argument ../x contains "..".
$ ksproxy check ssh web1 VAR=x uptime
DENIED: not on the allowlist for this target. Allowed: uptime; df -h. It was not sent to the reviewer: the first word sets an environment variable on the server.
```

When the model was asked and did not approve, the agent only gets `The reviewer did not approve it.` The model's reason goes to your log, not into the reply.

<details>
<summary>All endings, and what check shows for a command that would be reviewed</summary>

- `only read verbs are reviewed, and delete is not one`
- `a word contains a space, a control character or a double quote`
- `the first word sets an environment variable on the server`
- `this target's folder does not exist`
- `the argument --format=x is neither a simple flag nor a plain name or path`
- `the program rm is not one the reviewer may approve for this target`

A command that would go to the model is not sent by `ksproxy check`. It shows `NOT ON THE ALLOWLIST: a running session asks reviewer "groq"`.

</details>

## In the log

A reviewed call shows the model's reason, or why the review failed:

```
14:02:11  ssh   web1        ok          0.4s  journalctl -u k3s -n 50  (model: read-only log view)
14:02:40  ssh   web1        DENIED            systemctl restart k3s  [model refused: restarts a service]
14:03:30  ssh   web1        DENIED            ps aux  [review failed: reviewer timed out]
```

## Answers, repeats and the call budget

- **Only allow runs,** with a certainty listed in `accept`. `unsure` is never accepted.
- **Everything else is refused:** a timeout, an HTTP error, a redirect, a bad or oversized answer, a missing key.
- **Answers are kept** until the session ends, so the same command gets the same answer. Identical commands asked at the same time share one model call.
- **This saves cost; it is not a control.** A reworded command gets a fresh answer.
- **Call budget:** `maxCalls` per reviewer and session (default 200). Failed calls count. Past the limit, unlisted commands are refused with `review limit reached`.

## The key and the policy

- **One source:** that of `credentials.apiKey`. A `secret` source reads the store, then asks one hidden question ([SECRETS.md](SECRETS.md)). The key is never written to a file in the clear or to a log.
- **Hidden from programs:** the variable that a `secret` or `env` source names is removed from the environment of every program the session starts.
- **The policy and the reviewer settings stay in memory** of `ksproxy start`. The session folder only records that review is on, and the `programs` of a local target.
- **No key:** the log says `review is off: ` and the reason, and the target runs with its allow list only.

> [!WARNING]
> The `key` of a `secret` or `env` source may not name a variable the session needs, such as `PATH`, `HOME` or `SSH_*`.

<details>
<summary>The question, the typed key, the reasons for "review is off", and the refused names</summary>

Refused names for the `key` (and the old `keyEnv`): `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `PWD`, `OLDPWD`, `TERM`, `TMPDIR`, `LANG`, `LANGUAGE`, `TZ`, `DISPLAY`, `KUBECONFIG`, or a name starting with `LC_`, `SSH_`, `NODE_`, `NPM_`, `XDG_` or `KSPROXY_`.

When the store holds no value of a `secret` source, `start` asks one hidden question: `NAME for the reviewer REVIEWER (hidden, Enter to skip): `. A typed key is remembered in the store at once, before any call, since nothing checks it at start.

The reason after `review is off: ` is such as `credentials.apiKey: secrets NAME is not set; run ksproxy secrets set NAME` (`NAME is not set` for the old `keyEnv`), a text of the command, such as `NAME: the command failed (exit code N)`, `NAME: the remembered value cannot be read; replace it with ksproxy secrets set NAME`, or a text of a store that cannot be unlocked (see [How the store is unlocked](SECRETS.md#how-the-store-is-unlocked)).

</details>

## After a reconnect

`ksproxy reconnect TARGET` closes one target of the running `start` and opens it again ([RECONNECT.md](RECONNECT.md)). The key of the reviewer is not looked up again: `start` uses what it found when it began.

- **While it reconnects,** the review service has no entry for the target, and a call to it is refused at once.
- **Review comes back** when the review service runs and `start` holds the key (or none is needed). `start` then writes `REVIEW` after the `UP` line.
- **If the reconnect fails,** the target is not open, and has no review.

> [!NOTE]
> A key given after `start` began is not used: stop `start` and start it again.

<details>
<summary>The WARN lines of a reconnect, word for word</summary>

- When the review service does not run, because no target with review opened when `start` began or the service could not start, the line after `UP` is `WARN review is off: the review service is not running`. The target runs with its allow list only.
- When `start` holds no key of the reviewer, because no target of that reviewer opened when `start` began or no source gave the key then, the line is `WARN review is off: the running start holds no key of the reviewer REVIEWER`.
- `start` writes `REVIEW` with `reviewer NAME, accepts LEVELS` after the `UP` line of the target, or after the `WARN` line in its place.
- The command prints the last `WARN` line of the reconnect as its result, on stdout, with exit code 0: so `ksproxy reconnect` shows that review is off. An earlier `WARN` line of the same reconnect (the `WARN` in place of `UP`, for example) is printed on stderr before it. The `REVIEW` line is never the result: a target that keeps its review prints `UP`, or the `WARN` line in its place.

</details>

## What is sent to the provider

The policy, the kind and name of the target, and the words of the command. Nothing else: no output, no host name, no description, no credentials.

## Limits

> [!WARNING]
> **The model judges words, not effects.** `cat notes.txt` looks harmless even when the file holds a password. The agent writes the command, so it can try to make a harmful one look harmless. Keep write commands on the allow list.

- **Local targets:** the model decides which flags are fine; with a rule you write each flag yourself. Put no program in `programs` that starts other programs or writes outside the folder: `find`, `xargs`, `env`, `make`, `git`, interpreters.
- **Names that do not exist** pass the folder checks, and so does a glued value that names nothing yet (`-onew`), unless it names a `protect` entry. The checks say nothing about what a program does with the word.
- **The reason is in the audit log.** An agent that can read ksproxy's state folder can read it there.
- **A reviewer on `localhost`** is whatever program listens on that port. If your model server is down, another local program can answer, and it gets the key if it has one.
- **The review socket** is as open as the ssh sockets and the proxy ports. An agent with an unrestricted local shell can use up the call budget, but it cannot make a command run that way.
- **State folder:** a program that can write there can pretend to be the review service, the same power as editing the session files.
- **Check and run:** the folder checks run before the model is asked, so the gap between check and run is a few seconds longer than for a rule.
- **Shells:** the ssh word checks were made for sh, bash and zsh as the server's login shell.
- **Anthropic:** the Anthropic endpoint in this format is a compatibility layer. Check its current limits first.
