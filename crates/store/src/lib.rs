// Rust 2021 | crates/store/src/lib.rs | project store: .pframe files, recent list, last opened, saved view | all targets
//! Layout of the data directory:
//!
//! ```text
//! <root>/index.json            recent list, last opened project, saved view per project
//! <root>/projects/<id>.pframe  one project file each (the core's own format)
//! ```
//!
//! Every write goes to a temporary file first and is renamed, so a crash leaves the old file. Ids
//! come from this crate and are checked again whenever they are read back, so a damaged or
//! hand-edited `index.json` cannot point outside `projects/`.
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use pocketframe_core::persist::{load_project_from_path, save_project_to_path};
use pocketframe_core::{Document, PersistError};
use pocketframe_session::ViewState;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The recent list never grows past this; the least recently opened projects beyond it stay on disk
/// but are no longer listed.
pub const MAX_LISTED_PROJECTS: usize = 500;
const INDEX_FILE: &str = "index.json";
const PROJECTS_DIR: &str = "projects";
const PROJECT_EXTENSION: &str = "pframe";
const INDEX_VERSION: u32 = 1;
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ID_LEN: usize = 40;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    #[error("project file error: {0}")]
    Project(#[from] PersistError),
    #[error("index error: {0}")]
    Index(#[from] serde_json::Error),
    #[error("no project with id '{0}'")]
    UnknownProject(String),
    #[error("the project file for '{0}' is missing")]
    MissingFile(String),
    #[error("'{0}' is not a valid project id")]
    InvalidId(String),
}

/// Lower-case letters and digits only, so it is safe as a file name on every platform.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ProjectId(String);

impl ProjectId {
    pub fn parse(text: &str) -> Result<ProjectId, StoreError> {
        let valid = !text.is_empty()
            && text.len() <= MAX_ID_LEN
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if valid {
            Ok(ProjectId(text.to_string()))
        } else {
            Err(StoreError::InvalidId(
                text.chars().take(MAX_ID_LEN).collect(),
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for ProjectId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        ProjectId::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentEntry {
    pub id: ProjectId,
    pub name: String,
    pub created_ms: u64,
    pub modified_ms: u64,
    pub opened_ms: u64,
    /// Camera and selection when the project was last left (what "Continue" restores).
    #[serde(default)]
    pub view: Option<ViewState>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Index {
    version: u32,
    #[serde(default)]
    last_opened: Option<ProjectId>,
    #[serde(default)]
    entries: Vec<RecentEntry>,
}

impl Index {
    fn empty() -> Index {
        Index {
            version: INDEX_VERSION,
            last_opened: None,
            entries: Vec::new(),
        }
    }
}

/// Source of "now" in milliseconds since the Unix epoch; replaceable in tests.
pub type Clock = Box<dyn Fn() -> u64>;

pub fn system_clock() -> Clock {
    Box::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    })
}

pub struct ProjectStore {
    root: PathBuf,
    index: Index,
    clock: Clock,
    counter: u32,
}

/// A store plus what went wrong while opening it (the store is usable either way).
pub struct OpenedStore {
    pub store: ProjectStore,
    pub notes: Vec<String>,
}

impl ProjectStore {
    /// Opens (creating it if needed) the store in `root`. A missing index is rebuilt from the project
    /// files; an unreadable one is set aside as `index.json.damaged-<time>` and rebuilt. Entries whose
    /// file is gone are dropped.
    pub fn open(root: &Path, clock: Clock) -> Result<OpenedStore, StoreError> {
        fs::create_dir_all(root.join(PROJECTS_DIR))?;
        let mut notes = Vec::new();
        let index_path = root.join(INDEX_FILE);
        let loaded = match read_index(&index_path) {
            Ok(index) => index,
            Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                let aside = root.join(format!("{INDEX_FILE}.damaged-{}", clock()));
                match fs::rename(&index_path, &aside) {
                    Ok(()) => notes.push(format!(
                        "The project list was damaged ({error}); it was kept as {} and rebuilt.",
                        aside.file_name().and_then(|n| n.to_str()).unwrap_or("a backup")
                    )),
                    Err(rename_error) => notes.push(format!(
                        "The project list was damaged ({error}) and could not be set aside ({rename_error}); it was rebuilt."
                    )),
                }
                None
            }
        };
        let mut store = ProjectStore {
            root: root.to_path_buf(),
            index: loaded.unwrap_or_else(Index::empty),
            clock,
            counter: 0,
        };
        let had_index = !store.index.entries.is_empty();
        let projects_dir = store.root.join(PROJECTS_DIR);
        store.index.entries.retain(|e| {
            projects_dir
                .join(format!("{}.{PROJECT_EXTENSION}", e.id.as_str()))
                .is_file()
        });
        let known: HashSet<String> = store
            .index
            .entries
            .iter()
            .map(|e| e.id.as_str().to_string())
            .collect();
        let found = store.scan_unlisted(&known, &mut notes);
        let changed = !found.is_empty() || !had_index;
        store.index.entries.extend(found);
        if store
            .index
            .last_opened
            .as_ref()
            .is_some_and(|id| !store.index.entries.iter().any(|e| &e.id == id))
        {
            store.index.last_opened = None;
        }
        store.sort_and_trim();
        if changed || !notes.is_empty() {
            store.write_index()?;
        }
        Ok(OpenedStore { store, notes })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    /// Most recently opened first.
    pub fn recents(&self) -> &[RecentEntry] {
        &self.index.entries
    }

    pub fn entry(&self, id: &ProjectId) -> Option<&RecentEntry> {
        self.index.entries.iter().find(|e| &e.id == id)
    }

    pub fn find_by_name(&self, name: &str) -> Option<&RecentEntry> {
        self.index.entries.iter().find(|e| e.name == name)
    }

    pub fn last_opened(&self) -> Option<&RecentEntry> {
        self.index
            .last_opened
            .as_ref()
            .and_then(|id| self.entry(id))
    }

    /// Writes a new project file and lists it as opened now.
    pub fn create(
        &mut self,
        document: &Document,
        view: Option<&ViewState>,
    ) -> Result<ProjectId, StoreError> {
        let id = self.fresh_id();
        save_project_to_path(document, &self.file_path(&id))?;
        let now = self.now_ms();
        self.index.entries.push(RecentEntry {
            id: id.clone(),
            name: document.name().to_string(),
            created_ms: now,
            modified_ms: now,
            opened_ms: now,
            view: view.cloned(),
        });
        self.index.last_opened = Some(id.clone());
        self.sort_and_trim();
        self.write_index()?;
        Ok(id)
    }

    /// Saves the document and, when given, the view. The project stays where it is in the list.
    pub fn save(
        &mut self,
        id: &ProjectId,
        document: &Document,
        view: Option<&ViewState>,
    ) -> Result<(), StoreError> {
        let position = self.position(id)?;
        save_project_to_path(document, &self.file_path(id))?;
        let now = self.now_ms();
        let entry = &mut self.index.entries[position];
        entry.name = document.name().to_string();
        entry.modified_ms = now;
        if let Some(view) = view {
            entry.view = Some(view.clone());
        }
        self.write_index()
    }

    /// Remembers where the camera was and what was selected, without rewriting the project file.
    pub fn save_view(&mut self, id: &ProjectId, view: &ViewState) -> Result<(), StoreError> {
        let position = self.position(id)?;
        self.index.entries[position].view = Some(view.clone());
        self.write_index()
    }

    /// Loads a project and makes it the most recently opened one.
    pub fn open_project(
        &mut self,
        id: &ProjectId,
    ) -> Result<(Document, Option<ViewState>), StoreError> {
        let position = self.position(id)?;
        let path = self.file_path(id);
        if !path.is_file() {
            return Err(StoreError::MissingFile(
                self.index.entries[position].name.clone(),
            ));
        }
        let document = load_project_from_path(&path)?;
        let now = self.now_ms();
        let entry = &mut self.index.entries[position];
        entry.opened_ms = now;
        let view = entry.view.clone();
        self.index.last_opened = Some(id.clone());
        self.sort_and_trim();
        self.write_index()?;
        Ok((document, view))
    }

    /// Removes the project file and its list entry. Irreversible.
    pub fn delete(&mut self, id: &ProjectId) -> Result<(), StoreError> {
        let position = self.position(id)?;
        match fs::remove_file(self.file_path(id)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.index.entries.remove(position);
        if self.index.last_opened.as_ref() == Some(id) {
            self.index.last_opened = None;
        }
        self.write_index()
    }

    /// Drops a list entry whose file is gone (the file is not touched).
    pub fn forget(&mut self, id: &ProjectId) -> Result<(), StoreError> {
        let position = self.position(id)?;
        self.index.entries.remove(position);
        if self.index.last_opened.as_ref() == Some(id) {
            self.index.last_opened = None;
        }
        self.write_index()
    }

    // ----- internals --------------------------------------------------------------------------

    fn position(&self, id: &ProjectId) -> Result<usize, StoreError> {
        self.index
            .entries
            .iter()
            .position(|e| &e.id == id)
            .ok_or_else(|| StoreError::UnknownProject(id.as_str().to_string()))
    }

    fn file_path(&self, id: &ProjectId) -> PathBuf {
        self.root
            .join(PROJECTS_DIR)
            .join(format!("{}.{PROJECT_EXTENSION}", id.as_str()))
    }

    fn fresh_id(&mut self) -> ProjectId {
        loop {
            self.counter = self.counter.wrapping_add(1);
            let text = format!("p{:012x}{:04x}", self.now_ms(), self.counter & 0xffff);
            let id = ProjectId(text);
            if !self.file_path(&id).exists() && self.entry(&id).is_none() {
                return id;
            }
        }
    }

    fn sort_and_trim(&mut self) {
        self.index.entries.sort_by(|a, b| {
            b.opened_ms
                .cmp(&a.opened_ms)
                .then_with(|| b.modified_ms.cmp(&a.modified_ms))
        });
        self.index.entries.truncate(MAX_LISTED_PROJECTS);
    }

    fn write_index(&self) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec_pretty(&self.index)?;
        let path = self.root.join(INDEX_FILE);
        write_atomically(&path, &bytes)
    }

    /// Project files in `projects/` that the index does not know (index lost or older than the files).
    fn scan_unlisted(&self, known: &HashSet<String>, notes: &mut Vec<String>) -> Vec<RecentEntry> {
        let mut found = Vec::new();
        let Ok(listing) = fs::read_dir(self.root.join(PROJECTS_DIR)) else {
            return found;
        };
        let mut paths: Vec<PathBuf> = listing.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some(PROJECT_EXTENSION) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(id) = ProjectId::parse(stem) else {
                continue;
            };
            if known.contains(id.as_str()) || found.len() + known.len() >= MAX_LISTED_PROJECTS {
                continue;
            }
            match load_project_from_path(&path) {
                Ok(document) => {
                    let modified = fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or_else(|| self.now_ms());
                    found.push(RecentEntry {
                        id,
                        name: document.name().to_string(),
                        created_ms: modified,
                        modified_ms: modified,
                        opened_ms: modified,
                        view: None,
                    });
                }
                Err(error) => notes.push(format!("{} could not be read: {error}", path.display())),
            }
        }
        found
    }
}

fn read_index(path: &Path) -> Result<Option<Index>, StoreError> {
    let length = fs::metadata(path)?.len();
    if length > MAX_INDEX_BYTES {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "index.json is larger than 8 MiB",
        )));
    }
    let index: Index = serde_json::from_slice(&fs::read(path)?)?;
    if index.version != INDEX_VERSION {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("index version {} is not supported", index.version),
        )));
    }
    Ok(Some(index))
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let mut temp: OsString = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    fs::write(&temp, bytes)?;
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}

/// Where the app keeps its data on a desktop OS, from environment values supplied by the caller
/// (pure, so it can be tested). `None` when the needed variables are not set. On Android the app
/// passes `AndroidApp::internal_data_path()` instead.
pub fn default_data_dir(os: &str, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        "windows" => non_empty("APPDATA").map(|p| p.join("BloxSketch")),
        "macos" => non_empty("HOME").map(|p| {
            p.join("Library")
                .join("Application Support")
                .join("BloxSketch")
        }),
        _ => non_empty("XDG_DATA_HOME")
            .or_else(|| non_empty("HOME").map(|p| p.join(".local").join("share")))
            .map(|p| p.join("bloxsketch")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::sample::sample_document;
    use pocketframe_render::Camera;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};

    static DIR_COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("pocketframe-store-test-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ticking_clock() -> (Clock, Rc<Cell<u64>>) {
        let time = Rc::new(Cell::new(1_000_000));
        let handle = Rc::clone(&time);
        (Box::new(move || handle.get()), time)
    }

    fn open(dir: &TempDir) -> (ProjectStore, Rc<Cell<u64>>, Vec<String>) {
        let (clock, time) = ticking_clock();
        let opened = ProjectStore::open(&dir.0, clock).unwrap();
        (opened.store, time, opened.notes)
    }

    fn view(x: f32, zoom: f32) -> ViewState {
        ViewState {
            camera: Camera { x, y: 5.0, zoom },
            ..ViewState::default()
        }
    }

    fn doc(name: &str) -> Document {
        Document::new(name)
    }

    #[test]
    fn a_fresh_directory_gives_an_empty_store() {
        let dir = TempDir::new();
        let (store, _, notes) = open(&dir);
        assert!(store.recents().is_empty());
        assert!(store.last_opened().is_none());
        assert!(notes.is_empty());
        assert!(dir.0.join(PROJECTS_DIR).is_dir());
    }

    #[test]
    fn created_projects_load_back_with_their_view() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let id = store
            .create(&sample_document().unwrap(), Some(&view(12.0, 2.0)))
            .unwrap();
        let (document, restored) = store.open_project(&id).unwrap();
        assert_eq!(document.name(), "Sample app");
        assert_eq!(
            document.node_count(),
            sample_document().unwrap().node_count()
        );
        let restored = restored.unwrap();
        assert_eq!(
            restored.camera,
            Camera {
                x: 12.0,
                y: 5.0,
                zoom: 2.0
            }
        );
    }

    #[test]
    fn the_store_survives_a_restart() {
        let dir = TempDir::new();
        let id = {
            let (mut store, time, _) = open(&dir);
            let first = store.create(&doc("First"), None).unwrap();
            time.set(2_000_000);
            let second = store.create(&doc("Second"), Some(&view(1.0, 1.0))).unwrap();
            store.save_view(&second, &view(9.0, 3.0)).unwrap();
            let _ = first;
            second
        };
        let (store, _, notes) = open(&dir);
        assert!(notes.is_empty());
        assert_eq!(store.recents().len(), 2);
        let last = store.last_opened().unwrap();
        assert_eq!(last.id, id);
        assert_eq!(last.view.as_ref().unwrap().camera.x, 9.0);
    }

    #[test]
    fn recents_are_ordered_by_last_opened() {
        let dir = TempDir::new();
        let (mut store, time, _) = open(&dir);
        let a = store.create(&doc("A"), None).unwrap();
        time.set(1_000_100);
        let b = store.create(&doc("B"), None).unwrap();
        time.set(1_000_200);
        let c = store.create(&doc("C"), None).unwrap();
        let names: Vec<&str> = store.recents().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["C", "B", "A"]);
        time.set(1_000_300);
        store.open_project(&a).unwrap();
        let names: Vec<&str> = store.recents().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A", "C", "B"]);
        assert_eq!(store.last_opened().unwrap().id, a);
        let _ = (b, c);
    }

    #[test]
    fn saving_updates_the_name_and_keeps_the_list_position() {
        let dir = TempDir::new();
        let (mut store, time, _) = open(&dir);
        let a = store.create(&doc("A"), None).unwrap();
        time.set(1_000_100);
        let _b = store.create(&doc("B"), None).unwrap();
        time.set(1_000_200);
        store
            .save(&a, &doc("A renamed"), Some(&view(3.0, 1.5)))
            .unwrap();
        assert_eq!(store.recents()[1].name, "A renamed");
        assert_eq!(store.recents()[1].modified_ms, 1_000_200);
        assert_eq!(store.recents()[1].opened_ms, 1_000_000);
        assert_eq!(store.recents()[1].view.as_ref().unwrap().camera.x, 3.0);
    }

    #[test]
    fn saving_without_a_view_keeps_the_old_one() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let id = store.create(&doc("A"), Some(&view(7.0, 1.0))).unwrap();
        store.save(&id, &doc("A"), None).unwrap();
        assert_eq!(
            store.entry(&id).unwrap().view.as_ref().unwrap().camera.x,
            7.0
        );
    }

    #[test]
    fn delete_removes_file_entry_and_last_opened() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let id = store.create(&doc("A"), None).unwrap();
        let path = store.file_path(&id);
        assert!(path.is_file());
        store.delete(&id).unwrap();
        assert!(!path.exists());
        assert!(store.recents().is_empty());
        assert!(store.last_opened().is_none());
        assert!(matches!(
            store.delete(&id),
            Err(StoreError::UnknownProject(_))
        ));
    }

    #[test]
    fn a_missing_project_file_is_pruned_when_the_store_opens() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let keep = store.create(&doc("Keep"), None).unwrap();
        let lose = store.create(&doc("Lose"), None).unwrap();
        let lose_path = store.file_path(&lose);
        drop(store);
        fs::remove_file(lose_path).unwrap();
        let (store, _, _) = open(&dir);
        assert_eq!(store.recents().len(), 1);
        assert_eq!(store.recents()[0].id, keep);
        assert!(store.last_opened().is_none());
    }

    #[test]
    fn opening_a_project_whose_file_vanished_reports_it() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let id = store.create(&doc("A"), None).unwrap();
        fs::remove_file(store.file_path(&id)).unwrap();
        assert!(matches!(
            store.open_project(&id),
            Err(StoreError::MissingFile(_))
        ));
        store.forget(&id).unwrap();
        assert!(store.recents().is_empty());
    }

    #[test]
    fn a_damaged_index_is_set_aside_and_rebuilt_from_the_files() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        store.create(&doc("Alpha"), None).unwrap();
        store.create(&doc("Beta"), None).unwrap();
        drop(store);
        fs::write(dir.0.join(INDEX_FILE), b"{ this is not json").unwrap();
        let (store, _, notes) = open(&dir);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("damaged"));
        let mut names: Vec<&str> = store.recents().iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Alpha", "Beta"]);
        let backups = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("index.json.damaged-")
            })
            .count();
        assert_eq!(backups, 1);
    }

    #[test]
    fn a_missing_index_is_rebuilt_without_a_warning() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        store.create(&doc("Alpha"), None).unwrap();
        drop(store);
        fs::remove_file(dir.0.join(INDEX_FILE)).unwrap();
        let (store, _, notes) = open(&dir);
        assert!(notes.is_empty());
        assert_eq!(store.recents().len(), 1);
        assert!(store.last_opened().is_none());
    }

    #[test]
    fn an_unreadable_project_file_is_reported_but_does_not_block_the_store() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        store.create(&doc("Good"), None).unwrap();
        drop(store);
        fs::remove_file(dir.0.join(INDEX_FILE)).unwrap();
        fs::write(dir.0.join(PROJECTS_DIR).join("pbad.pframe"), b"garbage").unwrap();
        let (store, _, notes) = open(&dir);
        assert_eq!(store.recents().len(), 1);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("pbad.pframe"));
    }

    #[test]
    fn ids_that_could_escape_the_projects_folder_are_rejected() {
        for bad in [
            "",
            "../x",
            "a/b",
            "a\\b",
            "A",
            "x y",
            "p.pframe",
            "é",
            &"a".repeat(41),
        ] {
            assert!(ProjectId::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(ProjectId::parse("p0123abc").is_ok());
        let json = r#"{"version":1,"last_opened":"../../etc/passwd","entries":[]}"#;
        assert!(serde_json::from_str::<Index>(json).is_err());
    }

    #[test]
    fn a_tampered_index_with_a_bad_id_is_treated_as_damaged() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.0.join(PROJECTS_DIR)).unwrap();
        let entry =
            r#"{"id":"../../evil","name":"x","created_ms":1,"modified_ms":1,"opened_ms":1}"#;
        fs::write(
            dir.0.join(INDEX_FILE),
            format!(r#"{{"version":1,"last_opened":null,"entries":[{entry}]}}"#),
        )
        .unwrap();
        let (store, _, notes) = open(&dir);
        assert_eq!(notes.len(), 1);
        assert!(store.recents().is_empty());
    }

    #[test]
    fn an_index_from_a_newer_version_is_not_overwritten_silently() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.0.join(PROJECTS_DIR)).unwrap();
        fs::write(dir.0.join(INDEX_FILE), r#"{"version":99,"entries":[]}"#).unwrap();
        let (_, _, notes) = open(&dir);
        assert_eq!(notes.len(), 1);
        assert!(fs::read_dir(&dir.0).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("damaged")));
    }

    #[test]
    fn the_listed_projects_are_bounded() {
        let dir = TempDir::new();
        let (mut store, time, _) = open(&dir);
        for n in 0..(MAX_LISTED_PROJECTS + 3) {
            time.set(1_000_000 + n as u64);
            store.create(&doc(&format!("P{n}")), None).unwrap();
        }
        assert_eq!(store.recents().len(), MAX_LISTED_PROJECTS);
        assert_eq!(
            store.recents()[0].name,
            format!("P{}", MAX_LISTED_PROJECTS + 2)
        );
    }

    #[test]
    fn ids_never_repeat_even_when_the_clock_stands_still() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let mut seen = HashSet::new();
        for _ in 0..20 {
            assert!(seen.insert(store.create(&doc("A"), None).unwrap()));
        }
    }

    #[test]
    fn no_temporary_files_are_left_behind() {
        let dir = TempDir::new();
        let (mut store, _, _) = open(&dir);
        let id = store.create(&doc("A"), None).unwrap();
        store.save(&id, &doc("A"), Some(&view(1.0, 1.0))).unwrap();
        let leftovers = |path: PathBuf| {
            fs::read_dir(path)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                .count()
        };
        assert_eq!(leftovers(dir.0.clone()), 0);
        assert_eq!(leftovers(dir.0.join(PROJECTS_DIR)), 0);
    }

    #[test]
    fn data_dir_follows_each_platform_convention() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        assert_eq!(
            default_data_dir(
                "windows",
                &env(&[("APPDATA", "C:\\Users\\m\\AppData\\Roaming")])
            ),
            Some(PathBuf::from("C:\\Users\\m\\AppData\\Roaming").join("BloxSketch"))
        );
        assert_eq!(
            default_data_dir("macos", &env(&[("HOME", "/Users/m")])),
            Some(PathBuf::from(
                "/Users/m/Library/Application Support/BloxSketch"
            ))
        );
        assert_eq!(
            default_data_dir("linux", &env(&[("HOME", "/home/m")])),
            Some(PathBuf::from("/home/m/.local/share/bloxsketch"))
        );
        assert_eq!(
            default_data_dir(
                "linux",
                &env(&[("HOME", "/home/m"), ("XDG_DATA_HOME", "/data")])
            ),
            Some(PathBuf::from("/data/bloxsketch"))
        );
        assert_eq!(
            default_data_dir("linux", &env(&[("XDG_DATA_HOME", "")])),
            None
        );
        assert_eq!(default_data_dir("windows", &env(&[])), None);
    }
}
