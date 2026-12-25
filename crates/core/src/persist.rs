// Rust 2021 | crates/core/src/persist.rs | project file (.pframe zip: project.json + assets/) save and load | all targets (byte buffers; path helpers use std::fs)
use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::assets::{is_valid_asset_name, Asset, MAX_ASSET_BYTES};
use crate::document::Document;
use crate::error::PersistError;
use crate::node::{Node, NodeId};
use crate::zipio::{read_entries, ReadLimits, ZipBuilder};

pub const PROJECT_FORMAT: &str = "pocketframe-project";
pub const PROJECT_VERSION: u32 = 1;
pub const PROJECT_EXTENSION: &str = "pframe";
const PROJECT_JSON: &str = "project.json";
const ASSET_PREFIX: &str = "assets/";
const MAX_PROJECT_JSON_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2_000;
const MAX_TOTAL_BYTES: usize = 512 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct ProjectJson {
    format: String,
    version: u32,
    name: String,
    next_id: u64,
    roots: Vec<NodeId>,
    nodes: Vec<Node>,
    assets: Vec<AssetMeta>,
}

#[derive(Serialize, Deserialize)]
struct AssetMeta {
    name: String,
    #[serde(default)]
    roblox_asset_id: Option<u64>,
}

/// Serialises the document. The same document always produces the same bytes.
pub fn save_project(doc: &Document) -> Result<Vec<u8>, PersistError> {
    let project = ProjectJson {
        format: PROJECT_FORMAT.to_owned(),
        version: PROJECT_VERSION,
        name: doc.name().to_owned(),
        next_id: doc.next_id_value(),
        roots: doc.roots().to_vec(),
        nodes: doc
            .preorder()
            .into_iter()
            .filter_map(|id| doc.node(id).cloned())
            .collect(),
        assets: doc
            .assets()
            .values()
            .map(|asset| AssetMeta {
                name: asset.name.clone(),
                roblox_asset_id: asset.roblox_asset_id,
            })
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&project)?;

    let mut zip = ZipBuilder::new();
    zip.add(PROJECT_JSON, &json, true)?;
    for asset in doc.assets().values() {
        zip.add(
            &format!("{ASSET_PREFIX}{}", asset.name),
            &asset.bytes,
            false,
        )?;
    }
    Ok(zip.finish()?)
}

/// Parses and fully validates a project file; nothing is trusted until `Document::validate` passes.
pub fn load_project(bytes: &[u8]) -> Result<Document, PersistError> {
    let limits = ReadLimits {
        max_entries: MAX_ENTRIES,
        max_total_bytes: MAX_TOTAL_BYTES,
    };
    let wanted = |name: &str| -> Option<usize> {
        if name == PROJECT_JSON {
            Some(MAX_PROJECT_JSON_BYTES)
        } else {
            name.strip_prefix(ASSET_PREFIX)
                .filter(|file| is_valid_asset_name(file))
                .map(|_| MAX_ASSET_BYTES)
        }
    };
    let mut entries = read_entries(bytes, &limits, &wanted)?;

    let json = entries
        .remove(PROJECT_JSON)
        .ok_or_else(|| PersistError::BadFormat(format!("{PROJECT_JSON} is missing")))?;
    let project: ProjectJson = serde_json::from_slice(&json)?;
    if project.format != PROJECT_FORMAT {
        return Err(PersistError::BadFormat(format!(
            "unexpected format '{}'",
            project.format
        )));
    }
    if project.version == 0 || project.version > PROJECT_VERSION {
        return Err(PersistError::BadFormat(format!(
            "file version {} is not supported (this build reads up to {PROJECT_VERSION})",
            project.version
        )));
    }

    let mut assets = BTreeMap::new();
    for meta in &project.assets {
        let key = format!("{ASSET_PREFIX}{}", meta.name);
        let data = entries.remove(&key).ok_or_else(|| {
            PersistError::BadFormat(format!("bytes of asset '{}' are missing", meta.name))
        })?;
        let mut asset = Asset::from_bytes(meta.name.clone(), data)?;
        asset.roblox_asset_id = meta.roblox_asset_id;
        if assets.insert(meta.name.clone(), asset).is_some() {
            return Err(PersistError::BadFormat(format!(
                "asset '{}' is listed twice",
                meta.name
            )));
        }
    }
    Ok(Document::from_parts(
        project.name,
        project.next_id,
        project.roots,
        project.nodes,
        assets,
    )?)
}

/// Writes next to the target first and renames, so a crash never leaves a half-written project.
pub fn save_project_to_path(doc: &Document, path: &Path) -> Result<(), PersistError> {
    let bytes = save_project(doc)?;
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, &bytes)?;
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}

pub fn load_project_from_path(path: &Path) -> Result<Document, PersistError> {
    let length = std::fs::metadata(path)?.len();
    if length > MAX_TOTAL_BYTES as u64 {
        return Err(PersistError::TooLarge(format!(
            "project files are limited to {MAX_TOTAL_BYTES} bytes"
        )));
    }
    load_project(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::test_images::PNG_1X1;
    use crate::sample::sample_document;

    fn doc_with_asset() -> Document {
        let mut doc = sample_document().unwrap();
        let name = doc.import_asset("logo.png", PNG_1X1.to_vec()).unwrap();
        doc.set_roblox_asset_id(&name, Some(123_456)).unwrap();
        doc
    }

    fn rezip_with_json(bytes: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let limits = ReadLimits {
            max_entries: 100,
            max_total_bytes: 100_000_000,
        };
        let mut entries = read_entries(bytes, &limits, &|_| Some(10_000_000)).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&entries.remove(PROJECT_JSON).unwrap()).unwrap();
        edit(&mut json);
        let mut zip = ZipBuilder::new();
        zip.add(PROJECT_JSON, &serde_json::to_vec(&json).unwrap(), true)
            .unwrap();
        for (name, data) in entries {
            zip.add(&name, &data, false).unwrap();
        }
        zip.finish().unwrap()
    }

    #[test]
    fn save_then_load_gives_the_same_document() {
        let doc = doc_with_asset();
        let bytes = save_project(&doc).unwrap();
        let loaded = load_project(&bytes).unwrap();
        assert_eq!(loaded, doc);
        assert_eq!(
            loaded.asset("logo.png").unwrap().roblox_asset_id,
            Some(123_456)
        );
    }

    #[test]
    fn saving_is_deterministic() {
        let doc = doc_with_asset();
        assert_eq!(save_project(&doc).unwrap(), save_project(&doc).unwrap());
    }

    #[test]
    fn garbage_and_foreign_files_are_rejected() {
        assert!(load_project(b"").is_err());
        assert!(load_project(b"PK\x03\x04 broken").is_err());

        let mut zip = ZipBuilder::new();
        zip.add("something.txt", b"hi", true).unwrap();
        assert!(matches!(
            load_project(&zip.finish().unwrap()),
            Err(PersistError::BadFormat(_))
        ));

        let bytes = save_project(&doc_with_asset()).unwrap();
        let wrong_format = rezip_with_json(&bytes, |j| j["format"] = "other".into());
        assert!(matches!(
            load_project(&wrong_format),
            Err(PersistError::BadFormat(_))
        ));
        let future = rezip_with_json(&bytes, |j| j["version"] = 99.into());
        assert!(matches!(
            load_project(&future),
            Err(PersistError::BadFormat(_))
        ));
    }

    #[test]
    fn tampered_trees_are_rejected() {
        let bytes = save_project(&doc_with_asset()).unwrap();
        let wrong_parent = rezip_with_json(&bytes, |j| j["nodes"][1]["parent"] = 9999.into());
        assert!(load_project(&wrong_parent).is_err());
        let bad_rect = rezip_with_json(&bytes, |j| j["nodes"][1]["rect"]["w"] = (-4.0).into());
        assert!(load_project(&bad_rect).is_err());
        let low_counter = rezip_with_json(&bytes, |j| j["next_id"] = 2.into());
        assert!(load_project(&low_counter).is_err());
    }

    #[test]
    fn missing_or_mismatched_asset_bytes_are_rejected() {
        let bytes = save_project(&doc_with_asset()).unwrap();

        let mut without_asset = ZipBuilder::new();
        let limits = ReadLimits {
            max_entries: 100,
            max_total_bytes: 100_000_000,
        };
        let entries = read_entries(&bytes, &limits, &|_| Some(10_000_000)).unwrap();
        without_asset
            .add(PROJECT_JSON, &entries[PROJECT_JSON], true)
            .unwrap();
        assert!(matches!(
            load_project(&without_asset.finish().unwrap()),
            Err(PersistError::BadFormat(_))
        ));

        let mut wrong_bytes = ZipBuilder::new();
        wrong_bytes
            .add(PROJECT_JSON, &entries[PROJECT_JSON], true)
            .unwrap();
        wrong_bytes
            .add("assets/logo.png", b"not a png", false)
            .unwrap();
        assert!(load_project(&wrong_bytes.finish().unwrap()).is_err());
    }

    #[test]
    fn path_helpers_round_trip_and_leave_no_temp_file() {
        let dir = std::env::temp_dir().join(format!(
            "pocketframe-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("demo.{PROJECT_EXTENSION}"));

        let doc = doc_with_asset();
        save_project_to_path(&doc, &path).unwrap();
        save_project_to_path(&doc, &path).unwrap(); // overwrite works
        assert_eq!(load_project_from_path(&path).unwrap(), doc);
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1);
        assert!(load_project_from_path(&dir.join("missing.pframe")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
