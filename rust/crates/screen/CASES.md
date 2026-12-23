# The cases of the JavaScript tests of the screen

Each `test('...')` of `test/start-screen*.test.js` and the Rust test or recorded function that covers it. A case marked **Root** waits for the program.

## start-screen-places.test.js (`src/places.rs`)

Recorded: `signPlaces` (`sign_places_answers_as_node`).

| Case | Rust test |
| --- | --- |
| signPlaces: box drawing and block elements take one place, other signs those of placesOf | places::box_drawing_and_block_elements_take_one_place |

## start-screen-keys.test.js (`src/keys/tests.rs`)

Recorded: `readKeys`, `flushKeys` (`read_keys_answers_as_node`, `flush_keys_answers_as_node`).

| Case | Rust test |
| --- | --- |
| readKeys: the named keys | keys::tests::the_named_keys |
| readKeys: a typed sign is a key of its own, also a wide one or one of two UTF-16 units | keys::tests::a_typed_sign_is_a_key_of_its_own |
| readKeys: other control signs give nothing | keys::tests::other_control_signs_give_nothing |
| readKeys: an arrow that comes in two or three pieces is one key | keys::tests::an_arrow_in_pieces_is_one_key |
| readKeys: the start of a sequence waits in the state, and nothing else | keys::tests::the_start_of_a_sequence_waits_in_the_state |
| flushKeys: a lone esc after the wait is esc, the start of a sequence is dropped | keys::tests::after_the_wait_a_lone_esc_is_esc_and_the_start_of_a_sequence_is_dropped |
| readKeys: two escs in a row: the first is esc, the second waits | keys::tests::two_escs_the_first_is_esc_the_second_waits |
| readKeys: esc before a control sign or a sign past ASCII is esc, and that sign is read anew | keys::tests::esc_before_a_control_sign_or_a_sign_past_ascii_is_esc |
| readKeys: esc and a printable sign, as Alt and that sign, is dropped whole | keys::tests::esc_and_a_printable_sign_is_dropped_whole |
| readKeys: unknown sequences are dropped whole | keys::tests::unknown_sequences_are_dropped_whole |
| readKeys: a sequence broken by a sign outside it is dropped, and that sign is read anew | keys::tests::a_broken_sequence_is_dropped_and_the_sign_read_anew |
| readKeys: an unfinished sequence longer than the limit is dropped, and reading starts anew | keys::tests::a_sequence_longer_than_the_limit_is_dropped |
| readKeys: a paste gives one key with its text, no control sign, also when its marks come in pieces | keys::tests::a_paste_is_one_key_with_its_text |
| readKeys: a chunk of one Ctrl-C alone ends a paste without its end mark, and is ctrl-c | keys::tests::a_ctrl_c_alone_ends_a_paste |
| readKeys and flushKeys do not change the state given | the signature: both take `&State` |
| readKeys without a state starts from KEYS_START | keys::tests::read_keys_answers_as_node (`State::default()`) |
| readKeys: a paste that never ends keeps only its first 70000 signs | keys::tests::a_paste_that_never_ends_keeps_only_its_first_70000_units |
