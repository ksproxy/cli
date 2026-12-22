# Cases of the trunk

Each test of the JavaScript files that the recorded answers do not cover, and the Rust test that does. A row "answers" is covered by the recorded function.

| JavaScript | Test | Rust |
| --- | --- | --- |
| test/audit.test.js | clip cuts to the limit and marks the cut with an ellipsis | `text::clip_answers_as_node`, `text::clip_keeps_the_length` |
| test/audit.test.js | sanitizeForTerminal escapes bidi marks, zero-width characters and the BOM | `text::sanitize_escapes_bidi_marks_zero_width_characters_and_the_bom` |
| test/audit.test.js | sanitizeForTerminal escapes with lower-case four digit hex | the same |
| test/cut-help.test.js | sizeText gives bytes below 1 KiB, one decimal below 10 of a unit, and no decimal from 10 up | `text::size_text_answers_as_node`, `text::size_text_gives_one_decimal_below_10_and_none_from_10_up` |
