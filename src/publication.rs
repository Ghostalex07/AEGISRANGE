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
            message: "output target has no file name".to_owned(),
        });
    }
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let metadata = std::fs::metadata(parent).map_err(|error| {
        io_error(format!(
            "cannot access output parent directory '{}': {error}",
            parent.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(Phase4Error::OutputConflict {
            message: format!("output parent '{}' is not a directory", parent.display()),
        });
    }
    Ok(parent.to_path_buf())
}

/// Exclusive no-follow temporary sibling for a single output file.
pub struct AtomicNewFile {
    target: PathBuf,
    temp: Option<PathBuf>,
    file: Option<File>,
}

impl AtomicNewFile {
    pub fn create(target: &Path, store_path: &Path) -> Result<Self, Phase4Error> {
        match symlink_metadata(target) {
            Ok(_) => {
                return Err(Phase4Error::OutputConflict {
                    message: format!("output target already exists: {}", target.display()),
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io_error(format!(
                    "cannot inspect output target '{}': {error}",
                    target.display()
                )));
            }
        }
        if target == store_path {
            return Err(Phase4Error::OutputConflict {
                message: "output target must not be the evidence store".to_owned(),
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
                        target: target.to_path_buf(),
                        temp: Some(temp),
                        file: Some(file),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(io_error(format!(
                        "cannot create output temporary file '{}': {error}",
                        temp.display()
                    )));
                }
            }
        }
        Err(io_error("cannot allocate a unique output temporary file"))
    }

    pub fn writer(&mut self) -> &mut File {
        self.file.as_mut().expect("temporary output file is open")
    }

    pub fn target(&self) -> &Path {
        &self.target
    }

    pub fn sync_and_publish(mut self) -> Result<(), Phase4Error> {
        let file = self
            .file
            .take()
            .expect("temporary output file is open for publication");
        file.sync_all()
            .map_err(|error| io_error(format!("cannot sync temporary output file: {error}")))?;
        drop(file);
        let temp = self
            .temp
            .as_ref()
            .expect("temporary output path is present")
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
                sync_parent_dir(&self.target)?;
                Ok(())
            }
            Err(Errno::EXIST) => Err(Phase4Error::OutputConflict {
                message: format!(
                    "output target appeared before publication: {}",
                    self.target.display()
                ),
            }),
            Err(error) => Err(io_error(format!(
                "cannot publish output target '{}': {error}",
                self.target.display()
            ))),
        }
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

fn sync_parent_dir(target: &Path) -> Result<(), Phase4Error> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let dir = File::open(parent).map_err(|error| {
        io_error(format!(
            "cannot open output parent directory for sync '{}': {error}",
            parent.display()
        ))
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
        Err(error) => Err(io_error(format!(
            "cannot sync output parent directory '{}': {error}",
            parent.display()
        ))),
    }
}
