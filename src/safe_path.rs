use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, ResolveFlags, fstat, open, openat, openat2, statat,
};
use rustix::io::Errno;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathErrorCode {
    RootNotDirectory,
    PathInvalid,
    PathEscape,
    SymlinkRejected,
    NotRegularFile,
    OpenIoError,
}

impl PathErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RootNotDirectory => "ROOT_NOT_DIRECTORY",
            Self::PathInvalid => "PATH_INVALID",
            Self::PathEscape => "PATH_ESCAPE",
            Self::SymlinkRejected => "SYMLINK_REJECTED",
            Self::NotRegularFile => "NOT_REGULAR_FILE",
            Self::OpenIoError => "OPEN_IO_ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct PathError {
    code: PathErrorCode,
    message: String,
}

impl PathError {
    fn new(code: PathErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn with_relative(mut self, relative: &str) -> Self {
        self.message = format!(
            "{} (dataset path: {})",
            self.message,
            display_path(relative)
        );
        self
    }

    pub fn code(&self) -> PathErrorCode {
        self.code
    }

    pub fn exit_code(&self) -> u8 {
        crate::validation::EXIT_IO
    }
}

/// An explicitly trusted dataset root, opened once as a directory descriptor.
#[derive(Debug)]
pub struct DatasetRoot {
    fd: OwnedFd,
}

impl DatasetRoot {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, PathError> {
        let root = root.as_ref();
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NONBLOCK;
        let fd = open(root, flags, Mode::empty()).map_err(|error| {
            if error == Errno::NOTDIR {
                PathError::new(
                    PathErrorCode::RootNotDirectory,
                    "dataset root is not a directory",
                )
            } else {
                PathError::new(
                    PathErrorCode::OpenIoError,
                    format!("cannot open dataset root: {error}"),
                )
            }
        })?;
        let stat = fstat(&fd).map_err(|error| {
            PathError::new(
                PathErrorCode::OpenIoError,
                format!("cannot inspect dataset root: {error}"),
            )
        })?;
        if !FileType::from_raw_mode(stat.st_mode).is_dir() {
            return Err(PathError::new(
                PathErrorCode::RootNotDirectory,
                "dataset root is not a directory",
            ));
        }
        Ok(Self { fd })
    }

    /// Resolves and opens a relative dataset path without following symlinks.
    ///
    /// Uses `openat2` with `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS|RESOLVE_NO_MAGICLINKS`
    /// when the kernel supports it, with a component-by-component `openat` +
    /// `O_NOFOLLOW` fallback. The returned file is verified with `fstat` on the
    /// opened descriptor, not by path.
    pub fn open_file(&self, relative: &str) -> Result<File, PathError> {
        self.open_file_with(relative, |fd, path, flags, mode, resolve| {
            openat2(fd, path, flags, mode, resolve)
        })
    }

    fn open_file_with<F>(&self, relative: &str, openat2_op: F) -> Result<File, PathError>
    where
        F: Fn(&OwnedFd, &CStr, OFlags, Mode, ResolveFlags) -> rustix::io::Result<OwnedFd>,
    {
        let components =
            validate_relative_path(relative).map_err(|error| error.with_relative(relative))?;
        let c_path = CString::new(relative).map_err(|_| {
            PathError::new(PathErrorCode::PathInvalid, "path contains a NUL byte")
                .with_relative(relative)
        })?;

        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        match openat2_op(
            &self.fd,
            c_path.as_c_str(),
            flags,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
        ) {
            Ok(fd) => check_regular(fd, relative),
            Err(error) if openat2_unsupported(error) => {
                let fd = open_by_components(&self.fd, &components, relative)?;
                check_regular(fd, relative)
            }
            Err(Errno::LOOP) => Err(PathError::new(
                PathErrorCode::SymlinkRejected,
                "symlink in dataset path is not allowed",
            )
            .with_relative(relative)),
            Err(Errno::XDEV) => Err(PathError::new(
                PathErrorCode::PathEscape,
                "dataset path escapes the dataset root",
            )
            .with_relative(relative)),
            Err(error) => Err(PathError::new(
                PathErrorCode::OpenIoError,
                format!("cannot open dataset path: {error}"),
            )
            .with_relative(relative)),
        }
    }
}

fn display_path(path: &str) -> String {
    let mut shown = String::new();
    for character in path.chars().take(160) {
        shown.extend(character.escape_default());
    }
    if path.chars().count() > 160 {
        shown.push_str("...");
    }
    shown
}

fn openat2_unsupported(error: Errno) -> bool {
    error == Errno::NOSYS || error == Errno::INVAL || error == Errno::PERM
}

fn open_by_components(
    root: &OwnedFd,
    components: &[&str],
    relative: &str,
) -> Result<OwnedFd, PathError> {
    let mut current = root.try_clone().map_err(|error| {
        PathError::new(
            PathErrorCode::OpenIoError,
            format!("cannot clone dataset root descriptor: {error}"),
        )
        .with_relative(relative)
    })?;
    let Some((last, intermediates)) = components.split_last() else {
        return Err(
            PathError::new(PathErrorCode::PathInvalid, "dataset path has no components")
                .with_relative(relative),
        );
    };

    for component in intermediates {
        let next = openat(
            &current,
            *component,
            OFlags::RDONLY
                | OFlags::CLOEXEC
                | OFlags::NOFOLLOW
                | OFlags::DIRECTORY
                | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| {
            if error == Errno::NOTDIR
                && let Ok(stat) = statat(&current, *component, AtFlags::SYMLINK_NOFOLLOW)
                && FileType::from_raw_mode(stat.st_mode).is_symlink()
            {
                return PathError::new(
                    PathErrorCode::SymlinkRejected,
                    format!(
                        "symlink rejected at component '{}'",
                        display_path(component)
                    ),
                )
                .with_relative(relative);
            }
            map_fallback_error(error, relative, component)
        })?;
        current = next;
    }

    openat(
        &current,
        *last,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|error| map_fallback_error(error, relative, last))
}

fn map_fallback_error(error: Errno, relative: &str, component: &str) -> PathError {
    let error = if error == Errno::LOOP {
        PathError::new(
            PathErrorCode::SymlinkRejected,
            format!(
                "symlink rejected at component '{}'",
                display_path(component)
            ),
        )
    } else {
        PathError::new(
            PathErrorCode::OpenIoError,
            format!(
                "cannot open component '{}': {error}",
                display_path(component)
            ),
        )
    };
    error.with_relative(relative)
}

fn check_regular(fd: OwnedFd, relative: &str) -> Result<File, PathError> {
    let stat = fstat(&fd).map_err(|error| {
        PathError::new(
            PathErrorCode::OpenIoError,
            format!("cannot inspect dataset file: {error}"),
        )
        .with_relative(relative)
    })?;
    if !FileType::from_raw_mode(stat.st_mode).is_file() {
        return Err(PathError::new(
            PathErrorCode::NotRegularFile,
            "dataset path is not a regular file",
        )
        .with_relative(relative));
    }
    Ok(File::from(fd))
}

fn validate_relative_path(relative: &str) -> Result<Vec<&str>, PathError> {
    if relative.is_empty() || relative == "." {
        return Err(PathError::new(
            PathErrorCode::PathInvalid,
            "dataset path must not be empty",
        ));
    }
    if relative.starts_with('/') {
        return Err(PathError::new(
            PathErrorCode::PathEscape,
            "absolute dataset paths are not allowed",
        ));
    }
    if relative.contains('\0')
        || relative.contains('\\')
        || relative.contains(':')
        || relative.chars().any(char::is_control)
    {
        return Err(PathError::new(
            PathErrorCode::PathInvalid,
            "dataset path contains a forbidden character",
        ));
    }

    let mut components = Vec::new();
    let mut seen_normal = false;
    for component in relative.split('/') {
        match component {
            "" => {
                return Err(PathError::new(
                    PathErrorCode::PathInvalid,
                    "dataset path contains an empty component",
                ));
            }
            "." => {
                if seen_normal {
                    return Err(PathError::new(
                        PathErrorCode::PathInvalid,
                        "'.' is only allowed as a leading path prefix",
                    ));
                }
            }
            ".." => {
                return Err(PathError::new(
                    PathErrorCode::PathEscape,
                    "'..' components are not allowed",
                ));
            }
            normal => {
                seen_normal = true;
                components.push(normal);
            }
        }
    }

    if !seen_normal {
        return Err(PathError::new(
            PathErrorCode::PathInvalid,
            "dataset path has no file component",
        ));
    }
    Ok(components)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::Read;
    use std::sync::mpsc;
    use std::time::Duration;
    use std::{fs, os::unix::fs::symlink};
    use tempfile::tempdir;

    fn invalid(path: &str) -> PathErrorCode {
        validate_relative_path(path)
            .expect_err("invalid path")
            .code()
    }

    #[test]
    fn accepts_safe_relative_paths() {
        for path in [
            "input.jsonl",
            "./input.jsonl",
            "././dir/input.jsonl",
            "dir/sub/input.jsonl",
            "dir/with space.jsonl",
            "dir/áé.jsonl",
        ] {
            assert!(validate_relative_path(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn rejects_escape_and_invalid_components() {
        for path in [
            "../input.jsonl",
            "dir/../input.jsonl",
            "/tmp/input.jsonl",
            "//host/x",
        ] {
            assert_eq!(invalid(path), PathErrorCode::PathEscape, "{path}");
        }
        for path in [
            "",
            ".",
            "./",
            "dir/",
            "dir//input.jsonl",
            "dir/./input.jsonl",
            "dir/input.jsonl/",
            "a\\b.jsonl",
            "C:/input.jsonl",
            "input\n.jsonl",
            "input\0.jsonl",
            "dir/\u{7f}file",
            "dir/\u{85}file",
        ] {
            assert_eq!(invalid(path), PathErrorCode::PathInvalid, "{path:?}");
        }
    }

    #[test]
    fn root_open_accepts_directory_and_rejects_regular_file_and_missing_paths() {
        let dir = tempdir().expect("tempdir");
        let root = DatasetRoot::open(dir.path()).expect("directory root");
        let file = dir.path().join("file.jsonl");
        fs::write(&file, b"{}\n").expect("regular file");
        assert_eq!(
            DatasetRoot::open(&file)
                .expect_err("regular file root")
                .code(),
            PathErrorCode::RootNotDirectory
        );
        assert_eq!(
            DatasetRoot::open(dir.path().join("missing"))
                .expect_err("missing root")
                .code(),
            PathErrorCode::OpenIoError
        );
        fs::write(dir.path().join("data.jsonl"), b"{}\n").expect("dataset");
        let mut opened = root.open_file("data.jsonl").expect("open under root");
        let mut bytes = Vec::new();
        opened.read_to_end(&mut bytes).expect("read opened file");
        assert_eq!(bytes, b"{}\n".to_vec());
    }

    #[test]
    fn root_open_does_not_block_on_a_fifo() {
        let dir = tempdir().expect("tempdir");
        let fifo = dir.path().join("fifo");
        rustix::fs::mkfifoat(rustix::fs::CWD, &fifo, Mode::RUSR | Mode::WUSR).expect("create fifo");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = DatasetRoot::open(&fifo).map(|_| ()).map_err(|e| e.code());
            let _ = sender.send(result);
        });
        match receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(result) => assert_eq!(
                result.expect_err("FIFO is not a directory root"),
                PathErrorCode::RootNotDirectory
            ),
            Err(_) => panic!("opening a FIFO as dataset root must not block"),
        }
    }

    #[test]
    fn openat2_success_is_used_before_fallback() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("data.jsonl"), b"ok\n").expect("dataset");
        let root = DatasetRoot::open(dir.path()).expect("root");
        let calls = Cell::new(0u32);
        let mut file = root
            .open_file_with("data.jsonl", |fd, path, flags, mode, resolve| {
                calls.set(calls.get() + 1);
                openat2(fd, path, flags, mode, resolve)
            })
            .expect("openat2");
        assert_eq!(calls.get(), 1);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).expect("read");
        assert_eq!(bytes, b"ok\n".to_vec());
    }

    #[test]
    fn openat2_unsupported_errors_fall_back_to_component_walk() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("nested")).expect("nested dir");
        fs::write(dir.path().join("nested/data.jsonl"), b"fallback\n").expect("dataset");
        let root = DatasetRoot::open(dir.path()).expect("root");
        for errno in [Errno::NOSYS, Errno::INVAL, Errno::PERM] {
            let mut file = root
                .open_file_with("nested/data.jsonl", |_, _, _, _, _| Err(errno))
                .expect("fallback open");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).expect("read");
            assert_eq!(bytes, b"fallback\n".to_vec());
        }
    }

    #[test]
    fn openat2_other_errors_are_reported_without_fallback() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("data.jsonl"), b"ok\n").expect("dataset");
        let root = DatasetRoot::open(dir.path()).expect("root");
        let error = root
            .open_file_with("data.jsonl", |_, _, _, _, _| Err(Errno::NOENT))
            .expect_err("NOENT is not an unsupported-openat2 signal");
        assert_eq!(error.code(), PathErrorCode::OpenIoError);
        assert!(error.to_string().contains("data.jsonl"));
    }

    #[test]
    fn fallback_rejects_symlinks_at_final_and_intermediate_components() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("real")).expect("real dir");
        fs::write(dir.path().join("real/data.jsonl"), b"ok\n").expect("dataset");
        symlink(
            dir.path().join("real/data.jsonl"),
            dir.path().join("file-link.jsonl"),
        )
        .expect("file symlink");
        symlink(dir.path().join("real"), dir.path().join("dir-link")).expect("dir symlink");
        let root = DatasetRoot::open(dir.path()).expect("root");
        for path in ["file-link.jsonl", "dir-link/data.jsonl"] {
            let error = root
                .open_file_with(path, |_, _, _, _, _| Err(Errno::NOSYS))
                .expect_err("symlink must be rejected in fallback");
            assert_eq!(error.code(), PathErrorCode::SymlinkRejected, "{path}");
            assert!(error.to_string().contains(path));
        }
    }

    #[test]
    fn fallback_reports_regular_file_as_invalid_intermediate_component() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("not-a-dir"), b"x").expect("regular file");
        let root = DatasetRoot::open(dir.path()).expect("root");
        let error = root
            .open_file_with("not-a-dir/child.jsonl", |_, _, _, _, _| Err(Errno::NOSYS))
            .expect_err("intermediate file cannot be traversed");
        assert_eq!(error.code(), PathErrorCode::OpenIoError);
        assert!(error.to_string().contains("not-a-dir"));
        assert!(error.to_string().contains("not-a-dir/child.jsonl"));
    }

    #[test]
    fn fallback_is_never_entered_for_lexically_rejected_paths() {
        let dir = tempdir().expect("tempdir");
        let root = DatasetRoot::open(dir.path()).expect("root");
        let calls = Cell::new(0u32);
        for path in ["../escape.jsonl", "/etc/passwd", "bad\\name.jsonl"] {
            let error = root
                .open_file_with(path, |_, _, _, _, _| {
                    calls.set(calls.get() + 1);
                    Err(Errno::NOSYS)
                })
                .expect_err("invalid path");
            assert!(matches!(
                error.code(),
                PathErrorCode::PathEscape | PathErrorCode::PathInvalid
            ));
        }
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn openat2_success_rejects_symlinks_without_fallback() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("data.jsonl"), b"ok\n").expect("dataset");
        symlink(dir.path().join("data.jsonl"), dir.path().join("link.jsonl")).expect("symlink");
        let root = DatasetRoot::open(dir.path()).expect("root");
        let calls = Cell::new(0u32);
        let error = root
            .open_file_with("link.jsonl", |fd, path, flags, mode, resolve| {
                calls.set(calls.get() + 1);
                openat2(fd, path, flags, mode, resolve)
            })
            .expect_err("openat2 must reject symlink");
        assert_eq!(error.code(), PathErrorCode::SymlinkRejected);
        assert_eq!(calls.get(), 1);
    }
}
