# Kinds of your own

Give one of your programs its own name in the inventory, with its own group of targets and its own tool. The kind works as the [command kind](command.md) does. Block rules, secrets, ping, limits and what a rule opens are the same there.

**Contents**

- [In short](#in-short)
- [Set it up](#set-it-up)
- [The fields](#the-fields)
- [Names and labels](#names-and-labels)
- [How a call arrives](#how-a-call-arrives)
- [Where the kind shows](#where-the-kind-shows)
- [Block rules](#block-rules)
- [Examples](#examples)

## In short

- **One definition.** `"kinds": { "shop": { "program": ... } }` defines the kind `shop`, at the top level of the inventory.
- **Its own targets.** They stand under `targets.shop`, each with its own `env`, `allow` and other fields.
- **Its own tool.** The agent uses `shop_exec { target, command, timeout_seconds? }`.
- **No flag.** Choose the targets with the picker or `--all`, as for `sqlite` and `mcp`.
- **No build.** ksproxy reads the definition from your file.

> [!IMPORTANT]
> ksproxy does not know what the program does. A kind of your own around `ssh`, `kubectl` or `bash` gets the checks of `command`, not those of the `ssh` or `kubernetes` kind.

## Set it up

1. Add the kind and a target to `~/.config/ksproxy/inventory.json`:

   ```json
   {
     "kinds": {
       "shop": {
         "program": "shopctl",
         "args": ["--region", "eu"],
         "description": "Orders of the shop. Read only."
       }
     },
     "targets": {
       "shop": [
         {
           "name": "shop-eu",
           "env": { "SHOP_TOKEN": { "from": "secret", "key": "SHOP_TOKEN" } },
           "description": "the shop in Europe",
           "allow": ["orders list", "orders show *"]
         }
       ]
     }
   }
   ```

2. Test a rule. Nothing is run: `ksproxy check shop shop-eu orders list`
3. Check the target: `ksproxy doctor shop-eu`
4. Open it: `ksproxy start --all`

Step 2 prints this once `shopctl` is on your `PATH`:

```text
ALLOWED by rule: orders list
```

## The fields

**The definition,** under `kinds.NAME`:

| Field | Takes |
|---|---|
| `program` | Needed. As `program` of a [command target](command.md#the-fields). |
| `args` | Optional. Fixed arguments of every target of the kind. |
| `ping` | Optional. As [Ping](command.md#ping) of a command target. |
| `pingEvery` | Optional, only with `ping`. As [Ping](command.md#ping). |
| `label` | Optional. The kind column of the log: [Names and labels](#names-and-labels). |
| `description` | Optional. The text of the tool `NAME_exec` for the agent. Without it, the text of `command_exec`. |

**A target,** under `targets.NAME`:

| Field | Takes |
|---|---|
| `name` | As on every target: [RULES.md](../RULES.md#the-fields). |
| `args` | Optional. More fixed arguments, after those of the kind. |
| `env` | Optional. As `env` of a [command target](command.md#the-fields). |
| `description`, `allow`, `block`, `review` | As on a command target. |

- **`program`, `ping` and `pingEvery`** belong to the kind. On a target they are unknown fields.
- **Arguments** of the kind and of the target count together: at most 50. The agent cannot repeat an option of either, unless a rule names it.
- **A mistake in a definition** names the kind, also without a target: `inventory: kinds: shop: program: ...`.

## Names and labels

- **A name** is 2 to 16 small letters and digits, and starts with a letter.
- **A label** is 1 to 4 small letters, digits or `-`, and starts with a letter. Without one, it is the first four signs of the name.
- **Two kinds of your own** may have one label.
- **A kind of ksproxy with the same name,** added by a later version, wins. The file is then refused until you rename yours.

<details>
<summary>Names and labels that are refused</summary>

- A name of another form: `inventory: kinds: "Shop": name: must be 2 to 16 lower-case letters and digits, starting with a letter`.
- A label of another form: `inventory: kinds: "shop": label: must be 1 to 4 lower-case letters, digits and "-", starting with a letter`.
- A key, flag or label of a kind of ksproxy: `inventory: kinds: "ssh" is a kind of ksproxy itself; choose another name`.
- A word that ksproxy uses itself (`secrets`, `reviewers`, `reviewer`, `portforward`, `portforwards`, `targets`, `kinds`, `constructor`, `fwd`): `inventory: kinds: "secrets" is a word that ksproxy uses itself; choose another name`.
- A label of a kind of ksproxy, or `fwd`, written or by default: `inventory: kinds: "httpie": label: "http" is the label of a kind of ksproxy itself; write another "label"`.

</details>

## How a call arrives

As on the [command kind](command.md#how-commands-arrive). The program gets the `args` of the kind, then those of the target, then the agent's words. No shell reads them.

## Where the kind shows

- **Tool list:** `shop_exec` is listed when the inventory has a target of `shop`.
- **Commands:** `ksproxy check shop NAME WORDS`, `ksproxy list shop` and `ksproxy doctor NAME`.
- **Network:** `ksproxy expose default/shop` or `default/shop/shop-eu` ([what to name](../NETWORK-ACCESS.md#what-to-name)). `default/command` does not hold your kinds.
- **Web page:** the label of the kind stands beside its targets.
- **Several projects:** each may define `shop` in its own way. `ksproxy mcp --all-projects` lists one `shop_exec`, with `PROJECT: text` for each when the texts differ.
- **A change of the file:** The tool list follows the file at once; the targets and rules count from the next start.
- **An older ksproxy** refuses the file: `inventory: unknown key "kinds"`.

## Block rules

A `block` rule of a target refuses a command whatever `allow` holds, as on a [command target](command.md#block-rules).

## Examples

**Read-only:** list and show orders.

```json
{
  "kinds": { "shop": { "program": "shopctl", "args": ["--region", "eu"] } },
  "targets": {
    "shop": [
      {
        "name": "shop-read",
        "env": { "SHOP_TOKEN": { "from": "secret", "key": "SHOP_READ_TOKEN" } },
        "allow": ["orders list", "orders show *"]
      }
    ]
  }
}
```

- **Can do:** list the orders and show one of them.
- **Allowed:** `ksproxy check shop shop-read orders show 42`
- **Refused:** `ksproxy check shop shop-read orders cancel 42`: no rule names `cancel`.
- **Safety:** give the token the right to read orders only.

**Read and write:** also cancel one order.

```json
{
  "kinds": { "shop": { "program": "shopctl", "ping": "status", "pingEvery": 60 } },
  "targets": {
    "shop": [
      {
        "name": "shop-desk",
        "env": { "SHOP_TOKEN": { "from": "secret", "key": "SHOP_DESK_TOKEN" } },
        "allow": ["orders list", "orders show *", "orders cancel *"]
      }
    ]
  }
}
```

- **Can do:** read orders and cancel one at a time. `ksproxy start` also runs `shopctl status` every 60 seconds.
- **Allowed:** `ksproxy check shop shop-desk orders cancel 42`
- **Refused:** `ksproxy check shop shop-desk orders cancel 42 --force`: a flag is allowed only where a rule writes it.
- **Safety:** ksproxy does not know what `cancel` does. Give the token no more rights than the rules need.
