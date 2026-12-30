# Terminal screen

The second surface: `ksproxy start --interactive` (`-i`). One full screen in the person's own terminal and font.

## Parts, top to bottom

1. Header: ` ksproxy  default  running  4 targets: 3 up, 1 down`
2. Table: `KIND STATUS NAME DESCRIPTION ALLOWED`, at most 10 targets, never more than half of the window.
3. Divider with the counts ` 3 up · 1 down ` and a line of `─`.
4. Log, newest at the bottom; a row is cut with `…`.
5. Divider: `following`, `paused, 2 new lines`, or `search "TEXT": 3 of 40 lines`.
6. Keys bar, or a question on the bottom line (`stop ksproxy and close every target? y/n`).

## Colours

The screen sends only ANSI codes; the terminal decides the hex values.

| Code | Used for |
| --- | --- |
| 32 green | `UP`, `ok`, `OK`, `READY`, `REVIEW`, 2xx |
| 33 yellow | `ERROR`, `TIMEOUT`, `WARN`, `SKIPPED`, `exit <n>`, other web codes |
| 31 red | `DOWN`, `DENIED`, `FAIL` |
| 1;36 bold cyan | a key on the keys bar |
| 1;31 bold red | the key `q` |
| 7 reverse | the selected row and a search match |
| 2 dim | the screen behind a box, the hint of a search |

With `NO_COLOR` or `TERM=dumb` there is no colour.

## Keys bar

Each key is painted, the word stays plain: ` ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit`. A narrow window uses fewer words, never fewer keys.

## Boxes

Round corners `╭ ╮ ╰ ╯`, lines `─ │`, title in the top line, keys in the bottom line, a scroll bar of `█` and `░`. See TerminalBox.
