//! src/start-screen/install-icons.js: the font that draws the icons of the list of targets (src/start-screen/icons.ttf),
//! put into the fonts folder of the user before the screen of `start --interactive` opens.
//!
//! A stub of the trunk of 0.32.0: it writes nothing. See rust/PORT-032.md.

use ksp_base::Env;

/// `installIcons`: the path of the file it wrote, or None: the file holds the font already, something else than a regular
/// file is there, there is no fonts folder, or it could not be written. `platform` is `process.platform`.
pub fn install_icons(_env: &Env, _platform: &str) -> Option<String> {
    None
}
