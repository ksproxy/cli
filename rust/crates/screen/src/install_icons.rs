//! src/start-screen/install-icons.js: the font that draws the icons of the list of targets (src/start-screen/icons.ttf),
//! put into the fonts folder of the user before the screen of `start --interactive` opens.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use ksp_base::js::path;
use ksp_base::{Env, paths};

/// `ICON_FILE`.
const ICON_FILE: &str = "ksproxy-icons.ttf";
/// `ICON_SOURCE`, taken into the program.
const FONT: &[u8] = include_bytes!("../../../../src/start-screen/icons.ttf");

/// `fontsFolder`: None on another platform than macOS and Linux, and with no home folder.
fn fonts_folder(platform: &str, env: &Env) -> Option<String> {
    if platform != "darwin" && platform != "linux" {
        return None;
    }
    let absolute = |name: &str| env.get(name).filter(|value| path::is_absolute(value));
    if platform == "linux"
        && let Some(data) = absolute("XDG_DATA_HOME")
    {
        return Some(path::join(&[data, "fonts"]));
    }
    let home = absolute("HOME")?;
    Some(if platform == "darwin" {
        path::join(&[home, "Library", "Fonts"])
    } else {
        path::join(&[home, ".local", "share", "fonts"])
    })
}

/// `mkdirSync(folder, { recursive: true })`: whether a folder was made, which `create_dir_all` does not say and on which
/// the chmod hangs. The steps are those of Node: upwards until a folder is there, and an end when a path is "not there" a
/// second time (`HOME=/proc`).
fn make_folder(folder: &str) -> io::Result<bool> {
    let mut open = vec![folder.to_owned()];
    let mut missing: Vec<String> = Vec::new();
    let mut made = false;
    while let Some(next) = open.pop() {
        let Err(error) = fs::create_dir(&next) else {
            made = true;
            continue;
        };
        match error.kind() {
            ErrorKind::NotFound if !missing.contains(&next) => {
                missing.push(next.clone());
                let parent = path::dirname(&next);
                open.push(next);
                open.push(parent);
            }
            ErrorKind::NotFound | ErrorKind::PermissionDenied | ErrorKind::StorageFull | ErrorKind::NotADirectory => {
                return Err(error);
            }
            // Something is there: a folder, or a link to one, will do.
            _ => {
                if !fs::metadata(&next)?.is_dir() {
                    return Err(error);
                }
            }
        }
    }
    Ok(made)
}

/// `installIcons` with the bytes of the font given.
fn install(env: &Env, platform: &str, font: &[u8]) -> Option<String> {
    let folder = fonts_folder(platform, env)?;
    let file = path::join(&[&folder, ICON_FILE]);
    if make_folder(&folder).ok()? {
        fs::set_permissions(&folder, Permissions::from_mode(0o755)).ok()?;
    }
    // What stands there already: a symlink is not followed.
    match fs::symlink_metadata(&file) {
        Ok(found) => {
            if !found.is_file() || (found.len() == font.len() as u64 && fs::read(&file).ok()? == font) {
                return None;
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let temporary = temporary_name(&file).ok()?;
    write_through(&temporary, &file, |out| out.write_all(font)).ok()?;
    Some(file)
}

/// The name of the temporary file beside `file`: one of its own for each write.
fn temporary_name(file: &str) -> io::Result<String> {
    Ok(format!("{file}.{}.{}.tmp", std::process::id(), paths::random_hex(6)?))
}

/// `writeFont`: through a temporary file of the same folder and a rename, mode 0644. `fill` writes the bytes.
fn write_through(temporary: &str, file: &str, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(temporary)?;
        fill(&mut out)?;
        close(out)?;
        fs::set_permissions(temporary, Permissions::from_mode(0o644))?;
        fs::rename(temporary, file)
    })();
    // What had that name before is not ours to remove.
    if written
        .as_ref()
        .is_err_and(|error| error.kind() != ErrorKind::AlreadyExists)
    {
        fs::remove_file(temporary).ok();
    }
    written
}

/// Closes the file and says when that failed, as `writeFileSync` of Node does: a network folder can refuse the bytes
/// only here, and the drop of a `File` says nothing.
#[allow(unsafe_code)]
fn close(file: File) -> io::Result<()> {
    // SAFETY: the descriptor is taken out of the file, which no longer owns it, and closed once.
    if unsafe { libc::close(file.into_raw_fd()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// `installIcons`: the path of the file it wrote, or None: the file holds the font already, something else than a regular
/// file is there, there is no fonts folder, or it could not be written. `platform` is `process.platform`.
pub fn install_icons(env: &Env, platform: &str) -> Option<String> {
    install(env, platform, FONT)
}

#[cfg(test)]
mod tests;
