# The cases of the JavaScript tests of the screen

Each `test('...')` of `test/start-screen*.test.js` and the Rust test or recorded function that covers it. A case marked **Root** waits for the program.

## start-screen-places.test.js (`src/places.rs`)

Recorded: `signPlaces` (`sign_places_answers_as_node`).

| Case | Rust test |
| --- | --- |
| signPlaces: box drawing and block elements take one place, other signs those of placesOf | places::box_drawing_and_block_elements_take_one_place |
