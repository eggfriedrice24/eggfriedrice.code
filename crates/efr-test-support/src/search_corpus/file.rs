//! The corpus in a cached store file, for the search benches of `efr-store` and efrd,
//! which share the file. A file is built once per size, seed, schema and
//! [`CORPUS_VERSION`] below a dir of the caller (cargo's target temp dir, never
//! `/tmp`), and a test that writes to the store works on a copy.

use std::fs;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use efr_store::{Batch, Migrations};

use super::{CORPUS_VERSION, CorpusSize, SearchCorpus};
use crate::{TestClock, TestSupportError, open_store_file};

impl SearchCorpus {
    /// The name of the store file of the corpus `size` from `seed` in `shape`, such as
    /// `log` for the events only: it holds the newest migration, a hash of the SQL of
    /// every migration and [`CORPUS_VERSION`], so a corpus of a schema whose newest
    /// file changed before its release is built again.
    pub fn file_name(size: CorpusSize, seed: u64, shape: &str) -> Result<String, TestSupportError> {
        Ok(format!(
            "{}-seed{seed}-schema{}-{:016x}-gen{CORPUS_VERSION}-{shape}.sqlite",
            size.name(),
            Migrations::new().latest(),
            schema_hash()?,
        ))
    }

    /// The store file of the events of the corpus `size` from `seed`, with no index,
    /// below `dir`, built when it is missing: each turn is one batch, a minute after the
    /// one before. Two tests may build the same file at once: each builds in a dir of
    /// its own and renames the finished file into place, so a reader never sees half.
    pub async fn file(
        size: CorpusSize,
        seed: u64,
        dir: &Path,
    ) -> Result<PathBuf, TestSupportError> {
        let target = dir.join(SearchCorpus::file_name(size, seed, "log")?);
        if target.exists() {
            return Ok(target);
        }
        fs::create_dir_all(dir)
            .map_err(|source| TestSupportError::CreateDir { path: dir.to_path_buf(), source })?;
        let build = tempfile::tempdir_in(dir)
            .map_err(|source| TestSupportError::CreateTempDir { source })?;
        let path = build.path().join("efr.sqlite");
        let clock = TestClock::new();
        let store = open_store_file(&path, &clock).await?;
        for conversation in SearchCorpus::new(size, seed) {
            for turn in conversation.turns {
                let batch = turn
                    .into_iter()
                    .fold(Batch::new(), |batch, event| batch.event(conversation.id, event));
                clock.advance(Duration::from_secs(60));
                store
                    .writer()
                    .append(batch)
                    .await
                    .map_err(|source| TestSupportError::WriteStore { source })?;
            }
        }
        store.close().await;
        fs::rename(&path, &target)
            .map_err(|source| TestSupportError::StoreFile { path: target.clone(), source })?;
        Ok(target)
    }
}

/// A hash of the SQL of every migration of `efr-store`, in the order of their names.
/// The std hasher may change with the toolchain; that only builds a corpus again.
fn schema_hash() -> Result<u64, TestSupportError> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../efr-store/src/migrations");
    let read_dir = |source| TestSupportError::ReadMigrations { path: dir.clone(), source };
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).map_err(read_dir)? {
        let path = entry.map_err(read_dir)?.path();
        if path.extension().is_some_and(|ext| ext == "sql") {
            files.push(path);
        }
    }
    files.sort();
    let mut hasher = DefaultHasher::new();
    for file in files {
        fs::read(&file)
            .map_err(|source| TestSupportError::ReadMigrations { path: file.clone(), source })?
            .hash(&mut hasher);
    }
    Ok(hasher.finish())
}
