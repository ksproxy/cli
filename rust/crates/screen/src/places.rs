//! src/start-screen/places.js: the places of one sign on the full screen.

use ksp_wire::log_format::places_of;

/// The places of one sign: box drawing and block elements (U+2500 to U+259F) take one, as on every terminal, though
/// `places_of` of the log counts that range as wide. Every other sign takes the places of `places_of`.
pub fn sign_places(sign: char) -> usize {
    match sign {
        '\u{2500}'..='\u{259f}' => 1,
        _ => places_of(sign),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksp_base::answers;

    #[test]
    fn sign_places_answers_as_node() {
        answers::check("start-screen.places", "signPlaces", |args| {
            let sign = args[0].as_str().and_then(|s| s.chars().next()).ok_or("no sign")?;
            Ok(sign_places(sign).into())
        });
    }

    #[test]
    fn box_drawing_and_block_elements_take_one_place() {
        for sign in ['─', '│', '┌', '┘', '▌', '\u{2500}', '\u{259f}', 'a', '↑', '…'] {
            assert_eq!(sign_places(sign), 1, "{sign}");
        }
        // Just outside the range, places_of decides.
        for sign in ['\u{24ff}', '\u{25a0}', '\u{4e2d}'] {
            assert_eq!(sign_places(sign), 2, "{sign}");
        }
        assert_eq!(sign_places('\u{301}'), 0);
    }
}
