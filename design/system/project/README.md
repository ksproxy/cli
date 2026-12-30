ksproxy is one place for every connection your AI agents use. It puts your servers, clusters, databases, queues, HTTP APIs and MCP servers behind one MCP server with an allow list, and keeps their secrets in one place, so no agent ever holds a credential.

It has three surfaces: the web page of `ksproxy start --view` (tokens without a prefix), the landing page (`site-*` tokens) and the terminal screen of `ksproxy start --interactive`.

## Content fundamentals

Write plain, short, exact words. A message is a short text: an error, a refusal, a warning, a question, a status or a hint.

- Small first letter; names keep their spelling (`PostgreSQL`, `MCP`).
- No full stop at the end of a message of one sentence.
- A typed value stands in double quotes; a command to type stands bare.
- `;` between a reason and its fix, `:` between what and why. No long dash.
- Write `cannot` and `does not`. Write `1 rule` and `2 rules`, never `rule(s)`.
- One word, one meaning: **refused** (not denied, blocked or rejected), **allowlist**, **target**, **session**, **folder**, **project**, **kind**, **rule**, **agent**, **reviewer**.
- Status words and codes are never changed: `UP`, `DOWN`, `ok`, `DENIED`, `REFUSED`, `exit <n>`. The log shows a refused call as `DENIED`.
- On the web page, titles and labels start with a capital; values do not.
- Do not add a safety notice or a comment that nobody needs.

| Kind | Example |
| --- | --- |
| error | `inventory not found: "db1.json"; run ksproxy init to write one` |
| refusal | `the command "exec" is refused: no rule allows it` |
| status line | `FAIL web1: it does not answer` |
| question | `"web1" is up: reconnect? (y/n)` |
| hint | `no session is running; run ksproxy start to open one` |
| page | `Session stopped. Run ksproxy start again.` |

## Visual foundations

**Two themes.** Light (`bg`, `panel`, `text`) and dark, from the setting of the system, or chosen with the theme button (`data-theme`). The top bar is dark in both.

**Colour carries state.** `green` is up and ok. `red` is down and refused. `yellow` is the status text of a warning, and `warn-*` the ground of a warning. `blue` is links, focus, actions and allowed calls in a chart. Always add a word or a shape: a filled dot is up, a thick ring is down, an empty ring is unknown.

**Type.** `mono` for values (names, commands, rules, times, table cells); `sans` for words. System font stacks, no font files for text. Numbers in counts use tabular figures.

**Layout.** 15px text on the page, `page-width` at most, a `list-column` and a main area with `space-24` between panels. One column at 900px; phone rules at 480px. Anything you press is at least `size-44`.

**Surfaces.** Flat panels with a `line` border and `radius-base`. No shadow, except the open dropdown (`shadow-dropdown`). No gradient, no animation.

**Focus** is a 3px `blue` outline with 2px offset.

**Landing page.** A white or near black ground, one column of `site-width`, `site-accent` for links, code blocks with `radius-block`. Its colours differ from the web page on purpose of the source: do not mix them. The mark uses `mark-blue`, which equals the light `site-accent`, not `blue`.

**Known weak pairs** (kept as the source has them):

- `line` and `warn-line` are under 3:1: they are decoration.
- On the chosen item of the target list, the light `green`, `red` and `muted` dots on `code` are under 3:1.
- In dark, `code` against `panel` is about 1.2:1, so a chosen segment stands out weakly.
- `g1` to `g6` are marks, not text; in light some are under 4.5:1 on `bg` or `sel`.
- A disabled button (0.6 opacity) is faint.

## Iconography

- **Web page:** inline SVG from `icons.js`, 24 by 24 drawn at 18px, 2px line, round ends, `currentColor`. Each icon button has a name for a screen reader and a tooltip. See the Icons group.
- **Terminal:** its own font `ksproxy icons` (style `kind-icon`), one sign for each kind, installed by `start --interactive`. See the Terminal icons group.
- No emoji. The only text sign used as a mark is the tick after a copy.
- **Mark:** `ks` on a blue square. The web page writes the word `ksproxy` in mono bold.

## Using this system

- Set body text in `body`; `text` on `bg` or `panel`; second text in `muted`.
- Set commands, names and rules in `mono` with the `command`, `cell` or `rule` style.
- Put commands in the code block (`code`, `code-text`) with a copy button.
- Use `green` and `red` only for state, never for decoration.
- Build from the components; take spacing from `space-*` and corners from `radius-*`.
- Previews are static copies of the CSS of each component, with their values written in each file. An edit of a token on this page does not change them.
