# 14. A kind that the user defines himself

**PLAN ONLY, NOT STARTED.** The owner asked for the plan on 2026-12-24. He has not said to start. Start a step only when he says to start that step. Read `HANDOFF-CLOUD.md` first; its rules bind here.

**The owner's words (2026-12-24):**

- "also plan for how a new kind can be defined by the user, not by us"
- "let say if I have an custom cli, after run the command I can send the ping or any command periodically, and send the command directly via the cli like what we have"

**Goal:** the owner has a CLI of his own. He writes it into the inventory once, under a name of his choice. ksproxy sends a ping, or any command he names, on a timer, and shows the target `UP` or `DOWN` like every other kind. The agent sends commands through the CLI under his `allow` and `block` rules. No release of ksproxy is needed for it.

**Built in Rust** (plan 10: new work waits for the Rust version). Step 1 is small enough for today's version too, if he wants it before the Rust release; it is then built twice.

## What is there today

The kind `command` is most of it already:

| Wanted | `command` today |
| --- | --- |
| Name a CLI of your own, with fixed arguments | Yes: `program`, `args` |
| The token never reaches the agent | Yes: `env`, from a secret |
| The agent's commands go to the CLI under `allow`, `block`, `review` | Yes: the tool `command_exec` |
| A ping or any command on a timer | **No.** The health check asks only ksproxy's own service. A CLI whose server is down is found when a call fails |
| A name of its own: its tool for the agent, its label in the log | **No.** Every such target is a `command` target, with the label `cmd` |
| The CLI stays open between commands | **No.** Each call starts the program anew |

So three steps, each of use without the next.

## Step 1: a ping for a `command` target

**PREVIEW, NOT BUILT.**

```json
{
  "targets": {
    "command": [
      {
        "name": "shop-eu",
        "program": "/usr/local/bin/shopctl",
        "args": ["--region", "eu"],
        "env": { "SHOPCTL_TOKEN": { "from": "secret", "key": "SHOP_EU_TOKEN" } },
        "ping": "status --quick",
        "pingEvery": 60,
        "allow": ["orders list ...", "orders show *", "stock show *"]
      }
    ]
  }
}
```

- **`ping`** is the words of one command, written as the agent would write them. It may be any command of the CLI: a real ping, or one that keeps a login of the CLI fresh.
- **`pingEvery`** is the seconds between two pings: 5 to 3600, default 30, which is the health check of today.
- **When the target opens,** the ping runs once. Exit code 0 opens the target. Any other result skips it, with the first line of what the CLI printed as the error, secrets hidden.
- **On the timer,** the ping runs again. A ping that fails logs `DOWN` with that line; the next that passes logs `UP`.
- **The ping is the owner's own command.** It is not matched against `allow` or `block`, and it is no call in the log. It runs with the limits of a call: the private folder, the same environment, a time limit of 30 seconds.
- **`ksproxy doctor --command shop-eu`** runs the ping once and prints its result.
- **Without `ping`** everything is as today.

```text
14:02:10  cmd   shop-eu  UP
14:07:10  cmd   shop-eu  DOWN   shopctl: cannot reach the shop API
14:09:10  cmd   shop-eu  UP
```

**Code:** `rust/crates/data/src/command.rs` (the two fields; `open`, `probe` and `doctor` run the ping), `rust/crates/start/src/start/health.rs` (a period of its own for a target), `rust/crates/web/src/fields.rs`, `docs/kinds/command.md`, `docs/SERVICES.md`, `CHANGELOG.md`.

**Sessions:** one Sonnet session builds, test first; one Opus review.

## Step 2: a kind with a name of its own

**PREVIEW, NOT BUILT.** A new part `kinds` of the inventory file holds what the targets of one CLI share:

```json
{
  "kinds": {
    "shop": {
      "program": "/usr/local/bin/shopctl",
      "args": ["--output", "text"],
      "ping": "status --quick",
      "pingEvery": 60,
      "label": "shop",
      "description": "The admin CLI of the shop. One command per call, such as: orders list --since 1h"
    }
  },
  "targets": {
    "shop": [
      {
        "name": "shop-eu",
        "args": ["--region", "eu"],
        "env": { "SHOPCTL_TOKEN": { "from": "secret", "key": "SHOP_EU_TOKEN" } },
        "allow": ["orders list ...", "orders show *"]
      },
      {
        "name": "shop-us",
        "args": ["--region", "us"],
        "env": { "SHOPCTL_TOKEN": { "from": "secret", "key": "SHOP_US_TOKEN" } },
        "allow": ["orders list ..."]
      }
    ]
  }
}
```

What the owner gets for the name `shop`:

| Where | What |
| --- | --- |
| The agent | The tool `shop_exec { target, command, timeout_seconds? }`, with his `description`, listed only when a `shop` target is open |
| The log and `ksproxy status` | The label `shop` (at most 4 signs; without `label`, the first 4 of the name) |
| `ksproxy check` | `ksproxy check shop shop-eu orders list` |
| `ksproxy start` | The picker, `--all` and `--project`. No flag of its own |
| `ksproxy expose` | `default/shop/shop-eu`, `default/shop` |
| The web page | The targets stand under `shop` |

- **The rules are those of `command`:** words, `*`, `...`, `regex(...)`, `block`, `review`. Every check of `command` holds: no shell reads the words, a flag runs only when a rule writes it, the program may not lie in ksproxy's own folders.
- **A target adds to its kind:** its `args` come after those of the kind; `env`, `allow`, `block`, `review` and `description` are its own.
- **The name:** 2 to 16 small letters and digits, the first a letter. The name of a kind of ksproxy itself is an inventory error (`kinds.ssh: "ssh" is a kind of ksproxy itself`). When a later release brings a kind of the same name, the change log says so first.
- **Each project has its own `kinds`,** as it has its own targets.
- **Only the owner defines a kind.** It stands in the inventory, which the agent cannot write.

**What makes this step larger than it looks.** Today the list of kinds is fixed in the program (`ksp_kinds::all()`), and the names of a kind are fixed texts (`Names`, `Tool` in `rust/crates/base/src/traits.rs`). With this step the list depends on the inventory of each project. `ksproxy mcp` and `ksproxy expose` read no inventory, so the session file must carry the tool name, the label and the description of each own kind.

**Code:** `rust/crates/base/src/traits.rs` (`Names`, `Tool`, `Kinds`), `rust/crates/kinds/src/lib.rs`, `rust/crates/inventory/src/inventory.rs` and `raw_inventory.rs` (the part `kinds`), `rust/crates/data/src/command.rs` (the kind as a value with its names), the session file and `rust/crates/agent` (the tool list), `rust/crates/commands/src/cli.rs` (`check`), `rust/crates/start/src/rule_tester.rs`, `rust/crates/web/src/fields.rs`, `docs/KINDS.md` (it says today: "Nothing loads a kind from the inventory"), `docs/kinds/command.md`, `SECURITY.md`, `docs/LOGIC.md`.

**Sessions:** Opus writes the change of the list of kinds into `rust/INTERFACES.md` first. Then two Sonnet sessions at once: A, the inventory and the kind; B, the session file, the tool list, the page and the documents. Then one Opus attack (can an agent reach more through an own kind than through `command`?) and one Opus review.

**Fit:** a CLI whose commands are words, such as `orders list --since 1h`. A query language (SQL, CQL) does not fit: its texts are not plain words, so each one would need a rule that writes it out. Those stay kinds of ksproxy itself (plan 13).

**Later, the same way, if he asks:** an own kind over HTTP, built on `http` as this one is built on `command`.

## Step 3: the CLI stays open

Only needed for a CLI that holds its login inside the running program. A CLI that takes a token from its environment, or keeps its login in a file, works with steps 1 and 2.

**PREVIEW, NOT BUILT.**

```json
"kinds": {
  "shopsh": {
    "program": "/usr/local/bin/shopctl",
    "args": ["shell", "--region", "eu"],
    "stayOpen": true,
    "ping": "ping",
    "pong": "PONG"
  }
}
```

- **`start` starts the CLI once** when the target opens, and ends it when the target closes.
- **A command of the agent** is written to the input of the CLI as one line.
- **Where a reply ends:** after each command ksproxy writes the ping too. The reply is everything before the answer of the ping, which the owner names in `pong`.

```text
ksproxy writes:   orders list --since 1h
ksproxy writes:   ping
the CLI prints:   1041  paid  2 items
                  1042  open  1 item
                  PONG
the agent gets:   the two lines before PONG
```

- **On the timer** ksproxy writes the ping alone. No `PONG` within the time limit logs `DOWN`, and the CLI is ended and started again.
- **One call at a time** on such a target; a second one waits.
- **A time limit or the output limit** ends the CLI. It is started again, as `ksproxy reconnect` does.
- **What an earlier command left in the CLI stays** for the later ones (a chosen folder, a mode). His rules say which commands may run.

**Not sure yet, so a trial comes first.** Many programs hold their output back when it does not go to a terminal: the reply would then never arrive. The trial runs real CLIs (`redis-cli`, `psql`, `sqlite3`, a Python shell) both ways, on plain pipes and on a terminal that ksproxy makes for them. On a terminal a CLI also prints a prompt and repeats the input, and both must be cut out of the reply. The trial says which way holds; a "no" changes this step, and the owner hears it first.

**Code:** a new file `rust/crates/data/src/command/session.rs` (start, write a line, read up to the mark, start again), the list of started programs of plan 11 (the CLI must end with `start`), `rust/crates/start/src/start/again.rs` (reconnect).

**Sessions:** one Sonnet trial; Opus writes the design from its result; one Sonnet session builds; one Opus attack and one Opus review.

## Order

```mermaid
flowchart LR
    A["Step 1: ping"] --> B["Step 2: own name"]
    A --> T["Trial for step 3"]
    T --> C["Step 3: stays open"]
    B --> C
```

Steps 1 and 2 touch other files than plan 13, except the list of kinds and the documents, so they can run beside it.

## Done means, for each step

- The suite passes with every line covered, also in the Mac copy and as a user who is not root.
- The page `docs/kinds/command.md` shows the step with an example that a test runs.
- The Opus review leaves no Critical or Important finding open; for steps 2 and 3 the attack too.
- A release only with the owner's yes.
