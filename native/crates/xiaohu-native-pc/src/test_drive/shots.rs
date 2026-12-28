//! Pictures for whoever sits outside the program, asked for as in Classic: a file of the name `now` moved into the folder `XIAOHU_NATIVE_CAPTURE` names is
//! taken away, and the window's picture is written there as `frame-<number>.png`. No key is pressed for it and nothing of the desktop is in it.
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often the folder is looked at. (A question for one name: a few microseconds, on a thread of its own.)
const EVERY: Duration = Duration::from_millis(200);
/// So long a picture may take.
const PATIENCE: Duration = Duration::from_secs(10);

pub(super) fn begins() {
    let Some(folder) = std::env::var_os("XIAOHU_NATIVE_CAPTURE").filter(|v| !v.is_empty()).map(PathBuf::from) else { return };
    if !folder.is_dir() {
        return tracing::warn!("capture: {} is no folder: no pictures", folder.display());
    }
    let looks = move || {
        loop {
            std::thread::sleep(EVERY);
            if asked(&folder) {
                take(&folder);
            }
        }
    };
    match std::thread::Builder::new().name("bench-pictures".into()).spawn(looks) {
        Ok(_) => tracing::info!("capture: a file `now` in the capture folder asks for a picture"),
        Err(e) => tracing::warn!("capture: no pictures: {e}"),
    }
}

/// Whether somebody asks; the question is gone then. (One that cannot be taken away yet counts the next time.)
fn asked(folder: &Path) -> bool {
    let now = folder.join("now");
    now.is_file() && std::fs::remove_file(now).is_ok()
}

fn take(folder: &Path) {
    let path = folder.join(format!("frame-{}.png", crate::render::frames::now()));
    crate::render::pictures::want(&path);
    let turns = PATIENCE.as_millis() / EVERY.as_millis();
    for _ in 0..turns {
        std::thread::sleep(EVERY);
        match crate::render::pictures::there(&path) {
            Some(Ok(())) => return tracing::info!("capture: {} written", path.display()),
            Some(Err(why)) => return tracing::warn!("capture: {}: {why}", path.display()),
            None => {}
        }
    }
    tracing::warn!("capture: {} was not written in {} s", path.display(), PATIENCE.as_secs());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_counts_once() {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-capture-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!asked(&folder));
        std::fs::write(folder.join("now"), "").unwrap();
        assert!(asked(&folder) && !asked(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
