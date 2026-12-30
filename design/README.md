# Design

The design of ksproxy, kept next to the code.

| Folder | What it holds |
| --- | --- |
| `system/` | The design system: colours in both themes, type, spacing, components with a preview each, icons, the brand book (`system/project/README.md`) |
| `pages/` | Every designed page as an artboard: the web page (light, dark, phone), the site, the terminal screen (`pages/project/canvas.json` lists them) |

Both folders are the files of two Claude artifacts, "ksproxy design system" and "ksproxy pages". The files here and the artifacts hold the same content.

## Rule

Keep both up to date. A change to what a person sees (`src/web/page`, `site`, `src/start/screen`) changes the matching artboard and, where a value or a component changes, the design system, in the same piece of work.

Nothing here is part of the npm package.
