// Rust 2021 | crates/core/src/zipio.rs | zip read/write helpers with size limits | all targets
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use zip::result::ZipResult;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::PersistError;

/// Builds an in-memory zip. Timestamps are left at the zip default so identical input gives identical bytes.
pub struct ZipBuilder {
    writer: ZipWriter<Cursor<Vec<u8>>>,
}

impl Default for ZipBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ZipBuilder {
    pub fn new() -> Self {
        Self {
            writer: ZipWriter::new(Cursor::new(Vec::new())),
        }
    }

    /// `compress = false` stores the bytes as they are (use it for PNG/JPEG).
    pub fn add(&mut self, name: &str, bytes: &[u8], compress: bool) -> ZipResult<()> {
        let method = if compress {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        self.writer.start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )?;
        self.writer.write_all(bytes)?;
        Ok(())
    }

    pub fn finish(self) -> ZipResult<Vec<u8>> {
        Ok(self.writer.finish()?.into_inner())
    }
}

pub struct ReadLimits {
    pub max_entries: usize,
    pub max_total_bytes: usize,
}

/// Reads the entries for which `limit_for(name)` returns `Some(max_bytes)`; other entries are skipped.
/// Sizes are enforced while decompressing, not only from the declared header values.
pub fn read_entries(
    bytes: &[u8],
    limits: &ReadLimits,
    limit_for: &dyn Fn(&str) -> Option<usize>,
) -> Result<BTreeMap<String, Vec<u8>>, PersistError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    if archive.len() > limits.max_entries {
        return Err(PersistError::TooLarge(format!(
            "more than {} entries",
            limits.max_entries
        )));
    }
    let mut out = BTreeMap::new();
    let mut total = 0_usize;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_owned();
        let Some(limit) = limit_for(&name) else {
            continue;
        };
        if file.size() > limit as u64 {
            return Err(PersistError::TooLarge(format!(
                "'{name}' is larger than {limit} bytes"
            )));
        }
        let mut buffer = Vec::new();
        (&mut file)
            .take(limit as u64 + 1)
            .read_to_end(&mut buffer)?;
        if buffer.len() > limit {
            return Err(PersistError::TooLarge(format!(
                "'{name}' is larger than {limit} bytes"
            )));
        }
        total = total.saturating_add(buffer.len());
        if total > limits.max_total_bytes {
            return Err(PersistError::TooLarge(format!(
                "contents exceed {} bytes",
                limits.max_total_bytes
            )));
        }
        if out.insert(name.clone(), buffer).is_some() {
            return Err(PersistError::BadFormat(format!("duplicate entry '{name}'")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> ReadLimits {
        ReadLimits {
            max_entries: 10,
            max_total_bytes: 1000,
        }
    }

    #[test]
    fn round_trip_and_selection() {
        let mut zip = ZipBuilder::new();
        zip.add("a.txt", b"hello", true).unwrap();
        zip.add("skip.txt", b"ignored", true).unwrap();
        zip.add("img.bin", &[1, 2, 3], false).unwrap();
        let bytes = zip.finish().unwrap();

        let wanted = |name: &str| (name != "skip.txt").then_some(100);
        let entries = read_entries(&bytes, &limits(), &wanted).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries["a.txt"], b"hello");
        assert_eq!(entries["img.bin"], vec![1, 2, 3]);
    }

    #[test]
    fn output_is_deterministic() {
        let build = || {
            let mut zip = ZipBuilder::new();
            zip.add("a.txt", b"same", true).unwrap();
            zip.finish().unwrap()
        };
        assert_eq!(build(), build());
    }

    #[test]
    fn limits_are_enforced() {
        let mut zip = ZipBuilder::new();
        zip.add("big.txt", &[b'x'; 500], true).unwrap();
        zip.add("big2.txt", &[b'y'; 600], true).unwrap();
        let bytes = zip.finish().unwrap();

        // per-entry limit
        assert!(matches!(
            read_entries(&bytes, &limits(), &|_| Some(100)),
            Err(PersistError::TooLarge(_))
        ));
        // total limit
        assert!(matches!(
            read_entries(&bytes, &limits(), &|_| Some(700)),
            Err(PersistError::TooLarge(_))
        ));
        // entry count
        let few = ReadLimits {
            max_entries: 1,
            max_total_bytes: 10_000,
        };
        assert!(matches!(
            read_entries(&bytes, &few, &|_| Some(700)),
            Err(PersistError::TooLarge(_))
        ));
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(read_entries(b"definitely not a zip", &limits(), &|_| Some(10)).is_err());
        assert!(read_entries(&[], &limits(), &|_| Some(10)).is_err());
    }
}
