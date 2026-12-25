// Rust 2021 | crates/core/src/export/bundle.rs | writes the zip bundle that is handed to an AI | all targets
use std::collections::HashSet;

use crate::assets::ImageFormat;
use crate::document::Document;
use crate::error::ExportError;
use crate::node::NodeId;
use crate::zipio::ZipBuilder;

use super::prompt;
use super::roblox::{build_design_file, ExportWarning, LARGE_JSON_BYTES};
use super::schema::ExportFile;

#[derive(Debug, Clone)]
pub struct ExportOptions {
    /// Screens to export; `None` exports all of them. Exporting fewer screens keeps design.json small.
    pub screens: Option<Vec<NodeId>>,
    pub pretty_json: bool,
    /// Value for `ScreenGui.IgnoreGuiInset` in the generated script.
    pub ignore_gui_inset: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            screens: None,
            pretty_json: false,
            ignore_gui_inset: true,
        }
    }
}

/// A rendered PNG of one screen, produced by the renderer (not part of this crate yet).
#[derive(Debug, Clone)]
pub struct FramePreview {
    pub screen: NodeId,
    pub png: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ExportReport {
    pub screens: usize,
    pub nodes: usize,
    pub previews: usize,
    pub design_json_bytes: usize,
    /// design.json bytes / 4: a rule of thumb, not a tokenizer count.
    pub approx_tokens: usize,
    pub bundle_bytes: usize,
    pub warnings: Vec<ExportWarning>,
}

/// Builds the zip: `PROMPT.md`, `design.json`, `previews/*.png` (when given) and the used `assets/*`.
pub fn write_bundle(
    doc: &Document,
    options: &ExportOptions,
    previews: &[FramePreview],
) -> Result<(Vec<u8>, ExportReport), ExportError> {
    let mut build = build_design_file(doc, options.screens.as_deref(), options.ignore_gui_inset)?;

    let screen_names: Vec<String> = build.file.screens.iter().map(|s| s.name.clone()).collect();
    let stems = unique_file_stems(&screen_names);
    let mut preview_files: Vec<(String, &[u8])> = Vec::new();
    for (index, screen_id) in build.screen_ids.iter().enumerate() {
        let Some(preview) = previews.iter().find(|p| p.screen == *screen_id) else {
            continue;
        };
        if ImageFormat::sniff(&preview.png) != Some(ImageFormat::Png) {
            build.warnings.push(ExportWarning {
                path: screen_names[index].clone(),
                message: "preview is not a PNG and was left out".to_owned(),
            });
            continue;
        }
        let path = format!("previews/{}.png", stems[index]);
        build.file.screens[index].preview = Some(path.clone());
        preview_files.push((path, &preview.png));
    }

    refresh_notes(&mut build.file, &build.warnings);
    let mut json = serialize(&build.file, options.pretty_json)?;
    if json.len() > LARGE_JSON_BYTES {
        build.warnings.push(ExportWarning {
            path: "design.json".to_owned(),
            message: format!(
                "is large (about {} tokens); export fewer screens at a time if the AI truncates it",
                json.len() / 4
            ),
        });
        refresh_notes(&mut build.file, &build.warnings);
        json = serialize(&build.file, options.pretty_json)?;
    }

    let screen_info: Vec<(String, f32, f32)> = build
        .file
        .screens
        .iter()
        .map(|s| (s.name.clone(), s.design_size.width, s.design_size.height))
        .collect();
    let prompt_text = prompt::render(doc.name(), &screen_info, !preview_files.is_empty());

    let mut zip = ZipBuilder::new();
    zip.add("PROMPT.md", prompt_text.as_bytes(), true)?;
    zip.add("design.json", &json, true)?;
    for (path, bytes) in &preview_files {
        zip.add(path, bytes, false)?;
    }
    for name in &build.used_assets {
        if let Some(asset) = doc.asset(name) {
            zip.add(&format!("assets/{}", asset.name), &asset.bytes, false)?;
        }
    }
    let bytes = zip.finish()?;

    let report = ExportReport {
        screens: build.file.screens.len(),
        nodes: build.node_count,
        previews: preview_files.len(),
        design_json_bytes: json.len(),
        approx_tokens: json.len() / 4,
        bundle_bytes: bytes.len(),
        warnings: build.warnings,
    };
    Ok((bytes, report))
}

fn refresh_notes(file: &mut ExportFile, warnings: &[ExportWarning]) {
    file.notes = warnings.iter().map(ToString::to_string).collect();
}

fn serialize(file: &ExportFile, pretty: bool) -> Result<Vec<u8>, ExportError> {
    Ok(if pretty {
        serde_json::to_vec_pretty(file)?
    } else {
        serde_json::to_vec(file)?
    })
}

/// File-name-safe stems that stay unique on case-insensitive file systems.
fn unique_file_stems(names: &[String]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    names
        .iter()
        .map(|name| {
            let mut base: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(60)
                .collect();
            if base.is_empty() {
                base.push_str("screen");
            }
            let mut candidate = base.clone();
            let mut counter = 2_u32;
            while !used.insert(candidate.to_lowercase()) {
                candidate = format!("{base}-{counter}");
                counter += 1;
            }
            candidate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::test_images::PNG_1X1;
    use crate::geometry::Rect;
    use crate::node::{ImageData, Node};
    use crate::sample::sample_document;
    use crate::zipio::{read_entries, ReadLimits};
    use std::collections::BTreeMap;

    fn unpack(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let limits = ReadLimits {
            max_entries: 1000,
            max_total_bytes: 500_000_000,
        };
        read_entries(bytes, &limits, &|_| Some(100_000_000)).unwrap()
    }

    #[test]
    fn bundle_has_prompt_design_and_only_used_assets() {
        let mut doc = sample_document().unwrap();
        let used = doc.import_asset("used.png", PNG_1X1.to_vec()).unwrap();
        doc.import_asset("unused.png", PNG_1X1.to_vec()).unwrap();
        let login = doc.roots()[0];
        doc.add_node(
            Some(login),
            None,
            Node::image("Pic", Rect::new(0.0, 0.0, 10.0, 10.0), ImageData::new(used)),
        )
        .unwrap();

        let (bytes, report) = write_bundle(&doc, &ExportOptions::default(), &[]).unwrap();
        let files = unpack(&bytes);
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, vec!["PROMPT.md", "assets/used.png", "design.json"]);
        assert_eq!(report.screens, 2);
        assert_eq!(report.nodes, 22);
        assert_eq!(report.previews, 0);
        assert_eq!(report.bundle_bytes, bytes.len());
        assert_eq!(report.design_json_bytes, files["design.json"].len());
        assert_eq!(report.approx_tokens, report.design_json_bytes / 4);
        assert!(report
            .warnings
            .iter()
            .any(|w| w.message.contains("no Roblox asset id")));

        let design: serde_json::Value = serde_json::from_slice(&files["design.json"]).unwrap();
        assert_eq!(design["format"], "pocketframe-roblox-ui");
        assert_eq!(design["screens"].as_array().unwrap().len(), 2);
        assert_eq!(design["assets"][0]["file"], "assets/used.png");
        assert_eq!(
            design["notes"].as_array().unwrap().len(),
            report.warnings.len()
        );
        assert_eq!(files["assets/used.png"], PNG_1X1.to_vec());

        let prompt = String::from_utf8(files["PROMPT.md"].clone()).unwrap();
        assert!(prompt.contains("Sample app"));
        assert!(prompt.contains("No preview images"));
    }

    #[test]
    fn previews_are_included_and_referenced_from_the_screen() {
        let doc = sample_document().unwrap();
        let (login, home) = (doc.roots()[0], doc.roots()[1]);
        let previews = [
            FramePreview {
                screen: login,
                png: PNG_1X1.to_vec(),
            },
            FramePreview {
                screen: home,
                png: b"not a png".to_vec(),
            },
        ];
        let (bytes, report) = write_bundle(&doc, &ExportOptions::default(), &previews).unwrap();
        let files = unpack(&bytes);
        assert!(files.contains_key("previews/Login.png"));
        assert!(!files.contains_key("previews/Home.png"));
        assert_eq!(report.previews, 1);
        assert!(report
            .warnings
            .iter()
            .any(|w| w.path == "Home" && w.message.contains("not a PNG")));

        let design: serde_json::Value = serde_json::from_slice(&files["design.json"]).unwrap();
        assert_eq!(design["screens"][0]["preview"], "previews/Login.png");
        assert!(design["screens"][1].get("preview").is_none());
        let prompt = String::from_utf8(files["PROMPT.md"].clone()).unwrap();
        assert!(prompt.contains("A PNG preview of each screen"));
    }

    #[test]
    fn exporting_a_subset_leaves_the_other_screens_out() {
        let doc = sample_document().unwrap();
        let options = ExportOptions {
            screens: Some(vec![doc.roots()[1]]),
            pretty_json: true,
            ..ExportOptions::default()
        };
        let (bytes, report) = write_bundle(&doc, &options, &[]).unwrap();
        let files = unpack(&bytes);
        let design: serde_json::Value = serde_json::from_slice(&files["design.json"]).unwrap();
        assert_eq!(design["screens"].as_array().unwrap().len(), 1);
        assert_eq!(design["screens"][0]["name"], "Home");
        assert!(
            files["design.json"].windows(2).any(|w| w == b"\n "),
            "pretty output is indented"
        );
        assert_eq!(report.screens, 1);
    }

    #[test]
    fn bundles_are_byte_identical_for_identical_input() {
        let doc = sample_document().unwrap();
        let first = write_bundle(&doc, &ExportOptions::default(), &[])
            .unwrap()
            .0;
        let second = write_bundle(&doc, &ExportOptions::default(), &[])
            .unwrap()
            .0;
        assert_eq!(first, second);
    }

    #[test]
    fn preview_file_names_are_safe_and_unique_ignoring_case() {
        let names = ["Login", "login", "a/b", "", "Ünï"].map(String::from);
        let stems = unique_file_stems(&names);
        assert_eq!(stems, vec!["Login", "login-2", "a_b", "screen", "_n_"]);
    }

    #[test]
    fn oversized_designs_get_a_warning() {
        let mut doc = Document::new("big");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        for i in 0..1200 {
            doc.add_node(
                Some(screen),
                None,
                Node::rectangle(
                    format!("Rectangle number {i}"),
                    Rect::new(0.0, 0.0, 10.0, 10.0),
                ),
            )
            .unwrap();
        }
        let (_, report) = write_bundle(&doc, &ExportOptions::default(), &[]).unwrap();
        assert!(report.design_json_bytes > LARGE_JSON_BYTES);
        assert!(report.warnings.iter().any(|w| w.path == "design.json"));
    }
}
