// Rust 2021 | crates/app/src/storage.rs | opens the project folder for the app | all targets
use std::path::Path;

use pocketframe_store::{default_data_dir, system_clock, OpenedStore, ProjectStore};

/// The project store the app runs with, or none (the app still works, nothing is kept), plus
/// something to tell the person about how opening went.
pub struct Storage {
    pub store: Option<ProjectStore>,
    pub notice: Option<String>,
}

impl Storage {
    pub fn none() -> Storage {
        Storage {
            store: None,
            notice: None,
        }
    }

    pub fn unavailable(reason: impl Into<String>) -> Storage {
        Storage {
            store: None,
            notice: Some(reason.into()),
        }
    }

    pub fn from_opened(opened: OpenedStore) -> Storage {
        let mut notes = opened.notes.into_iter();
        let notice = notes.next().map(|first| match notes.count() {
            0 => first,
            more => format!("{first} (+{more} more)"),
        });
        Storage {
            store: Some(opened.store),
            notice,
        }
    }

    /// The store in `dir` with the system clock.
    pub fn open_dir(dir: &Path) -> Storage {
        match ProjectStore::open(dir, system_clock()) {
            Ok(opened) => Storage::from_opened(opened),
            Err(error) => Storage::unavailable(format!(
                "Projects cannot be kept: {} could not be opened ({error}).",
                dir.display()
            )),
        }
    }

    /// The per-user data folder of the desktop OS (`pocketframe_store::default_data_dir`).
    pub fn open_default() -> Storage {
        match default_data_dir(std::env::consts::OS, &|name| std::env::var_os(name)) {
            Some(dir) => Storage::open_dir(&dir),
            None => Storage::unavailable("Projects cannot be kept: no data folder is known."),
        }
    }
}
