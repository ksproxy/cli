# Set up your agent program

How to make each agent program start `ksproxy mcp`, so that the model you use can call your targets.

**Contents**

- [Before you start](#before-you-start)
- [Claude Code](#claude-code)
- [Codex CLI](#codex-cli)
- [Gemini CLI](#gemini-cli)
- [Cline](#cline)
- [Continue](#continue)
- [Cursor](#cursor)
- [LM Studio](#lm-studio)

## Before you start

ksproxy works with agent programs, not with models. A model such as DeepSeek or Llama needs a program that runs it and speaks MCP.

| Program | Models | Status |
|---|---|---|
| [Claude Code](#claude-code) | Claude | tried |
| [Codex CLI](#codex-cli) | OpenAI, and servers with OpenAI's Responses API, such as Ollama | tried |
| [Gemini CLI](#gemini-cli) | Gemini | tried |
| [Cline](#cline) | many, with DeepSeek and local Llama models | tried (CLI only) |
| [Continue](#continue) | many, with DeepSeek and local Llama models | not tried |
| [Cursor](#cursor) | the ones in Cursor's model list | not tried |
| [LM Studio](#lm-studio) | local models, such as Llama and DeepSeek | not tried |

- **Tried** means the program itself ran with the ksproxy entry, on Linux, without a login or a model. Each section says how far it got.
- **Not tried** means the entry comes from the program's own documents or source. Nobody ran it.

**Print your entry.** It holds the full paths on your machine, so the program finds ksproxy without your `PATH`:

```
ksproxy mcp-template claude
ksproxy mcp-template codex
ksproxy mcp-template gemini
ksproxy mcp-template cline
ksproxy mcp-template json
```

The first four print one command to run. `json` prints the `mcpServers` entry for a config file. With the program file it looks like this:

```json
{
  "mcpServers": {
    "ksproxy": {
      "command": "/home/you/.local/bin/ksproxy",
      "args": ["mcp"]
    }
  }
}
```

With the npm install, `command` is your `node`, and `args` starts with the Node flag and the script.

**One project or all.** Add the option to any `mcp-template` command:

| Option | The entry ends with | The agent gets |
|---|---|---|
| none | `"mcp"` | the default project |
| `--project NAME` | `"mcp", "--project", "NAME"` | one project |
| `--all-projects` | `"mcp", "--all-projects"` | every project that runs ([PROJECTS.md](PROJECTS.md)) |

```
ksproxy mcp-template codex --project shop
ksproxy mcp-template json --all-projects
```

**See that it works.** This check is the same for every program:

1. Start ksproxy in a terminal of its own:

   ```
   ksproxy start
   ```

2. Ask the agent: `List my ksproxy targets.`
3. Look at the `start` terminal. A `LIST` line shows that the call arrived.

## Claude Code

1. Print the command:

   ```
   ksproxy mcp-template claude
   ```

2. Run the printed line. It looks like this:

   ```
   claude mcp add ksproxy -- /home/you/.local/bin/ksproxy mcp
   ```

3. Check the entry:

   ```
   claude mcp list
   ```

- **Config file:** `~/.claude.json`.
- **Scope:** the entry is for the current folder. With `--all-projects` the command has `-s user`, for every folder.
- **Tried:** Claude Code 2.1.358 added the entry, and `claude mcp list` showed it as `Connected`.

## Codex CLI

1. Print the command:

   ```
   ksproxy mcp-template codex
   ```

2. Run the printed line. It looks like this:

   ```
   codex mcp add ksproxy -- /home/you/.local/bin/ksproxy mcp
   ```

3. Check the entry:

   ```
   codex mcp list
   ```

4. In a Codex session, type `/mcp` to see the tools.

**Config file:** `~/.codex/config.toml`, or `config.toml` in the folder that `CODEX_HOME` names. The command writes this, and you can write it by hand:

```toml
[mcp_servers.ksproxy]
command = "/home/you/.local/bin/ksproxy"
args = ["mcp"]
```

For one project, `args = ["mcp", "--project", "shop"]`. For every project, `args = ["mcp", "--all-projects"]`.

- **Variables:** Codex passes only a few variables to an MCP server, such as `HOME` and `PATH`.
- **Your folders:** if you set `KSPROXY_CONFIG_DIR`, `KSPROXY_STATE_DIR` or `XDG_CONFIG_HOME`, name them in the entry:

  ```toml
  env_vars = ["KSPROXY_CONFIG_DIR", "KSPROXY_STATE_DIR", "XDG_CONFIG_HOME"]
  ```

- **Add it again:** `codex mcp add` with the same name rewrites the entry and drops `env_vars`. Add the line again after each run.

- **Models:** OpenAI models. A DeepSeek or Llama model needs a server with OpenAI's Responses API. Codex has Ollama and LM Studio built in.
- **Tried:** Codex CLI 0.180.0 added and listed the entry. Its app server, which needs no login for this, listed the tools. It ran `list_targets` and an allowed `local_exec` call, and got a refusal for a call outside the rules.

## Gemini CLI

1. Go to your project folder, not your home folder. Run `gemini` there and accept the question about trust.
2. Print the command:

   ```
   ksproxy mcp-template gemini
   ```

3. Run the printed line in that folder. It looks like this:

   ```
   gemini mcp add ksproxy /home/you/.local/bin/ksproxy mcp
   ```

4. Check the entry:

   ```
   gemini mcp list
   ```

5. In a Gemini session, type `/mcp` to see the tools.

- **Config file:** `.gemini/settings.json` in the current folder. With `--all-projects` the command has `-s user`, which writes `~/.gemini/settings.json`.
- **By hand:** put the [`mcpServers` entry](#before-you-start) into either file.
- **Untrusted folder:** Gemini CLI turns MCP servers off there, also the ones in `~/.gemini/settings.json`.
- **Models:** Gemini models.
- **Tried:** Gemini CLI 0.74.1 added the entry. `gemini mcp list` showed it as `Connected` in a trusted folder. The tool list was not reached without a login.

## Cline

**Cline CLI:**

1. Print the command:

   ```
   ksproxy mcp-template cline
   ```

2. Run the printed line. It looks like this:

   ```
   cline mcp add ksproxy --yes -- /home/you/.local/bin/ksproxy mcp
   ```

3. Check the entry, in a folder that Cline trusts (run `cline` there once to trust it):

   ```
   cline config mcp
   ```

**Cline in VS Code:**

1. Click the **MCP Servers** icon.
2. Open the **Configure** tab.
3. Click **Configure MCP Servers**.
4. Put the [`mcpServers` entry](#before-you-start) into the file that opens.

- **Config file of the CLI:** `~/.cline/data/settings/cline_mcp_settings.json`. The variable `CLINE_MCP_SETTINGS_PATH` names another one.
- **Two forms:** `cline mcp add` writes `command` and `args` inside `"transport"`. The `json` entry works too.
- **Models:** pick the provider in Cline. DeepSeek, Ollama, LM Studio and any OpenAI-compatible API are among them.
- **Tried:** Cline CLI 3.0.77 added and listed the entry. On a prompt it started `ksproxy mcp` and asked for the tools. The model call then failed here. Cline in VS Code was not tried.

## Continue

1. In your workspace, make the folder `.continue/mcpServers`.
2. Save the entry there:

   ```
   mkdir -p .continue/mcpServers
   ksproxy mcp-template json > .continue/mcpServers/ksproxy.json
   ```

3. Switch Continue to Plan or Agent mode. Chat mode has no MCP tools.
4. Open **Tools** in the settings of Continue. Under **MCP Servers**, `ksproxy` should be **Active**.

- **Config file:** `.continue/mcpServers/ksproxy.json` in the workspace, or the same folder in `~/.continue`.
- **Models:** pick the provider in Continue. DeepSeek and Ollama, which runs Llama, are among them.
- **Not tried.** The entry and the steps come from the source of Continue.

## Cursor

1. Print the entry:

   ```
   ksproxy mcp-template json
   ```

2. Put it into `.cursor/mcp.json` in your project, or into `~/.cursor/mcp.json` for every project.
3. Restart Cursor, then do the [check above](#before-you-start).

- **Config file:** `.cursor/mcp.json` or `~/.cursor/mcp.json`.
- **Models:** the ones that Cursor's model list offers.
- **Not tried.** The paths and the format come from Cursor's npm package `@cursor/sdk`.

## LM Studio

1. Print the entry:

   ```
   ksproxy mcp-template json
   ```

2. In LM Studio, open the **Program** tab in the right sidebar.
3. Click **Install**, then **Edit mcp.json**.
4. Paste the `"ksproxy": { ... }` part inside `"mcpServers"`, and save.
5. Do the [check above](#before-you-start).

- **Config file:** `mcp.json`, opened from the app. LM Studio needs version 0.3.17 or later for MCP. It follows Cursor's notation.
- **Models:** the local models that you download. LM Studio marks the ones that are trained for tools with a hammer badge. Pick one of those.
- **Not tried.** The steps come from the documents of LM Studio.
