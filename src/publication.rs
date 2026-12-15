use crate::reconstruct::Phase4Error;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, symlink_metadata};
use std::io;
use std::path::{Path, PathBuf};

fn io_error(message: impl Into<String>) -> Phase4Error {
    Phase4Error::Io {
        message: message.into(),
    }
}

fn target_parent(target: &Path) -> Result<PathBuf, Phase4Error> {
    if target.file_name().is_none() {
        return Err(Phase4Error::OutputConflict {
            message: format!("target '{}' has no file name", target.display()),
        });
    }
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let metadata = std::fs::metadata(parent).map_err(|error| {
        io_error(format!(
            "cannot access target parent directory '{}': {error}",
            parent.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(Phase4Error::OutputConflict {
            message: format!("target parent '{}' is not a directory", parent.display()),
        });
    }
    Ok(parent.to_path_buf())
}

fn same_target(first: &Path, second: &Path) -> bool {
    let Some(first_name) = first.file_name() else {
        return false;
    };
    let Some(second_name) = second.file_name() else {
        return false;
    };
    if first_name != second_name {
        return false;
    }
    let first_parent = first
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let second_parent = second
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match (
        std::fs::canonicalize(first_parent),
        std::fs::canonicalize(second_parent),
    ) {
        (Ok(first), Ok(second)) => first == second,
        _ => first.parent() == second.parent(),
    }
}

fn validate_target_pair(
    output_target: &Path,
    manifest_target: &Path,
    store_path: &Path,
) -> Result<(), Phase4Error> {
    target_parent(output_target)?;
    target_parent(manifest_target)?;
    if same_target(output_target, manifest_target) {
        return Err(Phase4Error::OutputConflict {
            message: "output and manifest targets must be distinct paths".to_owned(),
        });
    }
    if same_target(output_target, store_path) || same_target(manifest_target, store_path) {
        return Err(Phase4Error::OutputConflict {
            message: "output and manifest targets must not resolve to the evidence store"
                .to_owned(),
        });
    }
    Ok(())
}

fn check_target_absent(target: &Path, label: &str) -> Result<(), Phase4Error> {
    match symlink_metadata(target) {
        Ok(_) => Err(Phase4Error::OutputConflict {
            message: format!("{label} target already exists: {}", target.display()),
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(format!(
            "cannot inspect {label} target '{}': {error}",
            target.display()
        ))),
    }
}

/// Exclusive no-follow temporary sibling for a single output or manifest file.
#[derive(Debug)]
pub struct AtomicNewFile {
    label: &'static str,
    target: PathBuf,
    temp: Option<PathBuf>,
    file: Option<File>,
}

impl AtomicNewFile {
    pub fn create(target: &Path, store_path: &Path) -> Result<Self, Phase4Error> {
        Self::create_labeled(target, "output", store_path)
    }

    pub fn create_manifest(target: &Path, store_path: &Path) -> Result<Self, Phase4Error> {
        Self::create_labeled(target, "manifest", store_path)
    }

    fn create_labeled(
        target: &Path,
        label: &'static str,
        store_path: &Path,
    ) -> Result<Self, Phase4Error> {
        check_target_absent(target, label)?;
        target_parent(target)?;
        if same_target(target, store_path) {
            return Err(Phase4Error::OutputConflict {
                message: format!("{label} target must not resolve to the evidence store"),
            });
        }
        let parent = target_parent(target)?;
        let file_name = target
            .file_name()
            .expect("file name checked above")
            .to_os_string();
        let mut base_temp = OsString::from(".");
        base_temp.push(&file_name);
        base_temp.push(".aegis-tmp");
        for attempt in 0..1000u32 {
            let mut name = base_temp.clone();
            if attempt > 0 {
                name.push(format!("-{attempt}"));
            }
            let temp = parent.join(name);
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => {
                    return Ok(Self {
                        label,
                        target: target.to_path_buf(),
                        temp: Some(temp),
                        file: Some(file),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(io_error(format!(
                        "cannot create {label} temporary file '{}': {error}",
                        temp.display()
                    )));
                }
            }
        }
        Err(io_error(format!(
            "cannot allocate a unique {label} temporary file"
        )))
    }

    pub fn writer(&mut self) -> &mut File {
        self.file.as_mut().expect("temporary output file is open")
    }

    pub fn target(&self) -> &Path {
        &self.target
    }

    /// Flush and sync the temporary file, closing the writer before publication.
    pub fn prepare(&mut self) -> Result<(), Phase4Error> {
        let file = self.file.take().ok_or_else(|| {
            io_error(format!(
                "{} temporary file was already prepared",
                self.label
            ))
        })?;
        file.sync_all().map_err(|error| {
            io_error(format!(
                "cannot sync temporary {} file: {error}",
                self.label
            ))
        })?;
        drop(file);
        Ok(())
    }

    /// Publish the prepared temporary file with a no-replace rename.
    pub fn publish(&mut self) -> Result<(), Phase4Error> {
        if self.file.is_some() {
            return Err(io_error(format!(
                "{} temporary file must be prepared before publication",
                self.label
            )));
        }
        let temp = self
            .temp
            .as_ref()
            .expect("temporary file path is present")
            .clone();
        match renameat_with(
            CWD,
            temp.as_path(),
            CWD,
            self.target.as_path(),
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => {
                self.temp = None;
                Ok(())
            }
            Err(Errno::EXIST) => Err(Phase4Error::OutputConflict {
                message: format!(
                    "{} target appeared before publication: {}",
                    self.label,
                    self.target.display()
                ),
            }),
            Err(error) => Err(io_error(format!(
                "cannot publish {} target '{}': {error}",
                self.label,
                self.target.display()
            ))),
        }
    }

    /// Attempt to sync the parent directory after publishing.
    pub fn sync_parent(&self) -> Result<(), Phase4Error> {
        sync_parent_dir(&self.target).map_err(|error| Phase4Error::Io {
            message: format!("{} target parent sync failed: {error}", self.label),
        })
    }

    pub fn sync_and_publish(mut self) -> Result<(), Phase4Error> {
        self.prepare()?;
        self.publish()?;
        self.sync_parent()
    }
}

impl Drop for AtomicNewFile {
    fn drop(&mut self) {
        self.file.take();
        if let Some(temp) = self.temp.take() {
            let _ = std::fs::remove_file(temp);
        }
    }
}

fn incomplete_after_output(output_target: &Path, context: &str) -> Phase4Error {
    match std::fs::remove_file(output_target) {
        Ok(()) => Phase4Error::PublicationIncomplete {
            message: format!(
                "{context}; published output '{}' was removed and manifest was not published",
                output_target.display()
            ),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Phase4Error::PublicationIncomplete {
                message: format!(
                    "{context}; output '{}' is no longer present and manifest was not published",
                    output_target.display()
                ),
            }
        }
        Err(error) => Phase4Error::PublicationIncomplete {
            message: format!(
                "{context}; cleanup of uncommitted output failed, output remains at '{}': {error}",
                output_target.display()
            ),
        },
    }
}

fn publish_pair_with_hook<F>(
    output: &mut AtomicNewFile,
    manifest: &mut AtomicNewFile,
    hook: F,
) -> Result<(), Phase4Error>
where
    F: FnOnce(&Path, &Path) -> Result<(), Phase4Error>,
{
    output.prepare()?;
    manifest.prepare()?;
    output.publish()?;
    if let Err(error) = output.sync_parent() {
        return Err(incomplete_after_output(
            output.target(),
            &format!("output parent directory sync failed after publish: {error}"),
        ));
    }
    if let Err(error) = hook(output.target(), manifest.target()) {
        return Err(incomplete_after_output(
            output.target(),
            &format!("manifest publication failed after output publish: {error}"),
        ));
    }
    if let Err(error) = manifest.publish() {
        return Err(incomplete_after_output(
            output.target(),
            &format!("manifest publication failed after output publish: {error}"),
        ));
    }
    if let Err(error) = manifest.sync_parent() {
        return Err(Phase4Error::PublicationIncomplete {
            message: format!(
                "manifest '{}' was published but parent directory sync failed; durable commit not confirmed: {error}",
                manifest.target().display()
            ),
        });
    }
    Ok(())
}

/// Build, sync and publish an output temp, then its manifest temp as commit marker.
pub fn build_and_publish_replay_pair<T, FO, FM>(
    output_target: &Path,
    manifest_target: &Path,
    store_path: &Path,
    build_output: FO,
    build_manifest: FM,
) -> Result<(), Phase4Error>
where
    FO: FnOnce(&mut File) -> Result<T, Phase4Error>,
    FM: FnOnce(&mut File, &T) -> Result<(), Phase4Error>,
{
    validate_target_pair(output_target, manifest_target, store_path)?;
    let mut output = AtomicNewFile::create_labeled(output_target, "output", store_path)?;
    let mut manifest = AtomicNewFile::create_labeled(manifest_target, "manifest", store_path)?;
    let built = build_output(output.writer())?;
    build_manifest(manifest.writer(), &built)?;
    let mut output = output;
    let mut manifest = manifest;
    publish_pair_with_hook(&mut output, &mut manifest, |_, _| Ok(()))
}

fn sync_parent_dir(target: &Path) -> Result<(), String> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let dir = File::open(parent).map_err(|error| {
        format!(
            "cannot open parent directory '{}': {error}",
            parent.display()
        )
    })?;
    match dir.sync_all() {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(format!(
            "cannot sync parent directory '{}': {error}",
            parent.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write as _;
    use tempfile::tempdir;

    fn create_pair(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let store = dir.join("store.db");
        fs::write(&store, b"store").expect("store");
        let output = dir.join("out.jsonl");
        let manifest = dir.join("manifest.json");
        (store, output, manifest)
    }

    fn put_temp(target: &Path) -> PathBuf {
        let parent = target
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file_name = target.file_name().expect("file name");
        let mut base = OsString::from(".");
        base.push(file_name);
        base.push(".aegis-tmp");
        let temp = parent.join(base);
        fs::write(&temp, b"orphan").expect("orphan temp");
        temp
    }

    #[test]
    fn pair_success_prepares_both_before_publishing_and_manifest_last() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        build_and_publish_replay_pair(
            &output,
            &manifest,
            &store,
            |writer| {
                writer.write_all(b"output-bytes").expect("write output");
                // Neither target may exist before both temps are built/synced.
                assert!(!output.exists());
                assert!(!manifest.exists());
                Ok(())
            },
            |writer, _| {
                writer.write_all(b"manifest-bytes").expect("write manifest");
                assert!(!output.exists());
                assert!(!manifest.exists());
                Ok(())
            },
        )
        .expect("publish pair");
        assert_eq!(fs::read(&output).expect("output"), b"output-bytes");
        assert_eq!(fs::read(&manifest).expect("manifest"), b"manifest-bytes");
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
    }

    #[test]
    fn manifest_write_failure_before_publish_cleans_both_temps() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let error = build_and_publish_replay_pair(
            &output,
            &manifest,
            &store,
            |writer| {
                writer.write_all(b"output-bytes").expect("write output");
                Ok(())
            },
            |_writer, _| {
                Err(Phase4Error::Io {
                    message: "injected manifest temp failure".to_owned(),
                })
            },
        )
        .expect_err("manifest staging failure");
        assert_eq!(error.exit_code(), 3);
        assert!(!output.exists());
        assert!(!manifest.exists());
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
    }

    #[test]
    fn manifest_publish_failure_after_output_publish_cleans_output_and_returns_26() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let mut output_file =
            AtomicNewFile::create_labeled(&output, "output", &store).expect("output temp");
        let mut manifest_file =
            AtomicNewFile::create_labeled(&manifest, "manifest", &store).expect("manifest temp");
        output_file
            .writer()
            .write_all(b"output-bytes")
            .expect("write output");
        manifest_file
            .writer()
            .write_all(b"manifest-bytes")
            .expect("write manifest");
        let result = publish_pair_with_hook(&mut output_file, &mut manifest_file, |out, man| {
            // Simulate manifest target racing into existence after output publish.
            assert!(out.exists());
            fs::write(man, b"racing-manifest").expect("race file");
            Ok(())
        });
        drop(output_file);
        drop(manifest_file);
        let error = result.expect_err("manifest publish failure");
        assert_eq!(error.code(), "REPLAY_PUBLICATION_INCOMPLETE");
        assert_eq!(error.exit_code(), 26);
        assert!(!output.exists(), "just-published output removed");
        assert_eq!(
            fs::read(&manifest).expect("racing manifest untouched"),
            b"racing-manifest"
        );
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
    }

    #[test]
    fn cleanup_failure_reports_uncommitted_output_path() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let mut output_file =
            AtomicNewFile::create_labeled(&output, "output", &store).expect("output temp");
        let mut manifest_file =
            AtomicNewFile::create_labeled(&manifest, "manifest", &store).expect("manifest temp");
        output_file
            .writer()
            .write_all(b"output-bytes")
            .expect("write output");
        manifest_file
            .writer()
            .write_all(b"manifest-bytes")
            .expect("write manifest");
        let result = publish_pair_with_hook(&mut output_file, &mut manifest_file, |out, man| {
            // Make cleanup fail deterministically: replace output with a directory.
            fs::remove_file(out).expect("remove output");
            fs::create_dir(out).expect("directory at output");
            fs::write(man, b"racing-manifest").expect("race file");
            Ok(())
        });
        drop(output_file);
        drop(manifest_file);
        let error = result.expect_err("cleanup failure");
        assert_eq!(error.code(), "REPLAY_PUBLICATION_INCOMPLETE");
        assert_eq!(error.exit_code(), 26);
        assert!(
            error
                .to_string()
                .contains(output.to_str().expect("utf8 path")),
            "message must identify uncommitted output: {error}"
        );
        assert!(output.is_dir(), "cleanup failure left path for inspection");
        assert_eq!(
            fs::read(&manifest).expect("racing manifest untouched"),
            b"racing-manifest"
        );
    }

    #[test]
    fn simulated_interruption_between_renames_leaves_output_without_manifest() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let mut output_file =
            AtomicNewFile::create_labeled(&output, "output", &store).expect("output temp");
        let mut manifest_file =
            AtomicNewFile::create_labeled(&manifest, "manifest", &store).expect("manifest temp");
        output_file
            .writer()
            .write_all(b"output-bytes")
            .expect("write output");
        manifest_file
            .writer()
            .write_all(b"manifest-bytes")
            .expect("write manifest");
        output_file.prepare().expect("prepare output");
        manifest_file.prepare().expect("prepare manifest");
        output_file.publish().expect("publish output");
        // Simulate interruption by dropping the unpublished manifest temp.
        drop(manifest_file);
        assert!(output.exists());
        assert!(!manifest.exists());
        assert_eq!(
            fs::read(&output).expect("uncommitted output"),
            b"output-bytes"
        );
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
        drop(output_file);

        // A rerun from scratch with fresh targets succeeds.
        let rerun_output = dir.path().join("out2.jsonl");
        let rerun_manifest = dir.path().join("manifest2.json");
        build_and_publish_replay_pair(
            &rerun_output,
            &rerun_manifest,
            &store,
            |writer| {
                writer.write_all(b"new-output").expect("write");
                Ok(())
            },
            |writer, _| {
                writer.write_all(b"new-manifest").expect("write");
                Ok(())
            },
        )
        .expect("rerun");
        assert_eq!(fs::read(rerun_output).expect("rerun output"), b"new-output");
        assert_eq!(
            fs::read(rerun_manifest).expect("rerun manifest"),
            b"new-manifest"
        );
    }

    #[test]
    fn output_publish_race_leaves_target_unchanged_and_cleans_manifest_temp() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let mut output_file =
            AtomicNewFile::create_labeled(&output, "output", &store).expect("output temp");
        let mut manifest_file =
            AtomicNewFile::create_labeled(&manifest, "manifest", &store).expect("manifest temp");
        output_file
            .writer()
            .write_all(b"output-bytes")
            .expect("write output");
        manifest_file
            .writer()
            .write_all(b"manifest-bytes")
            .expect("write manifest");
        fs::write(&output, b"racing-output").expect("race output");
        output_file.prepare().expect("prepare output");
        manifest_file.prepare().expect("prepare manifest");
        let error = output_file.publish().expect_err("no-replace failure");
        drop(output_file);
        drop(manifest_file);
        assert_eq!(error.exit_code(), 3);
        assert_eq!(error.code(), "OUTPUT_CONFLICT");
        assert_eq!(fs::read(&output).expect("racing output"), b"racing-output");
        assert!(!manifest.exists());
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
    }

    #[test]
    fn output_build_failure_before_publish_cleans_temps_and_sibling_temp_is_same_parent() {
        let dir = tempdir().expect("tempdir");
        let (store, output, manifest) = create_pair(dir.path());
        let staged = AtomicNewFile::create(&output, &store).expect("output temp");
        assert_eq!(
            staged.temp.as_ref().and_then(|path| path.parent()),
            output.parent()
        );
        drop(staged);
        let error = build_and_publish_replay_pair(
            &output,
            &manifest,
            &store,
            |writer| -> Result<(), Phase4Error> {
                writer.write_all(b"partial").expect("write partial output");
                Err(Phase4Error::Io {
                    message: "injected output temp failure".to_owned(),
                })
            },
            |_, _| Ok(()),
        )
        .expect_err("output staging failure");
        assert_eq!(error.exit_code(), 3);
        assert!(!output.exists());
        assert!(!manifest.exists());
        for entry in fs::read_dir(dir.path()).expect("read dir") {
            let name = entry.expect("entry").file_name();
            assert!(!name.to_string_lossy().contains(".aegis-tmp"));
        }
    }

    #[test]
    fn rejects_same_target_alias_store_collision_and_orphan_temp_collision() {
        let dir = tempdir().expect("tempdir");
        let (store, output, _manifest) = create_pair(dir.path());
        let error = build_and_publish_replay_pair(
            &output,
            &dir.path().join(".").join("out.jsonl"),
            &store,
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .expect_err("same target alias");
        assert_eq!(error.code(), "OUTPUT_CONFLICT");
        assert!(!output.exists());

        let alias_store = dir.path().join(".").join("store.db");
        let error = AtomicNewFile::create(&alias_store, &store).expect_err("store collision");
        assert_eq!(error.code(), "OUTPUT_CONFLICT");

        // Existing orphan temp with generated name is skipped safely.
        let orphan = put_temp(&output);
        let temp_file = AtomicNewFile::create(&output, &store).expect("skip existing temp name");
        assert_eq!(fs::read(&orphan).expect("orphan preserved"), b"orphan");
        assert!(temp_file.temp.is_some());
        assert_eq!(
            temp_file.temp.as_ref().unwrap(),
            &dir.path().join(".out.jsonl.aegis-tmp-1")
        );
    }
}
