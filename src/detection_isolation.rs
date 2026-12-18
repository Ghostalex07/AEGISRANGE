use serde::Serialize;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

pub const ISOLATION_PROFILE_BWRAP_V1: &str = "aegis.sandbox.bubblewrap.v1";
pub const ISOLATED_FILESYSTEM_MODEL: &str = "minimal-readonly-root-private-work-private-tmp";
pub const ISOLATED_NETWORK_MODEL: &str = "unshared-network-namespace";
pub const SUPPORTED_BWRAP_VERSION: &str = "0.9.0";
pub const SUPPORTED_PRLIMIT_VERSION: &str = "util-linux 2.39.3";

pub const MIN_ISOLATION_MEMORY_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_ISOLATION_MEMORY_BYTES: u64 = 4096 * 1024 * 1024;
pub const MIN_ISOLATION_FILE_SIZE_BYTES: u64 = 1024 * 1024;
pub const MAX_ISOLATION_FILE_SIZE_BYTES: u64 = 256 * 1024 * 1024;
pub const MIN_ISOLATION_WORKSPACE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_ISOLATION_WORKSPACE_BYTES: u64 = 1024 * 1024 * 1024;
pub const MIN_ISOLATION_OPEN_FILES: u64 = 32;
pub const MAX_ISOLATION_OPEN_FILES: u64 = 4096;
pub const MIN_ISOLATION_PROCESSES: u64 = 32;
pub const MAX_ISOLATION_PROCESSES: u64 = 4096;
pub const MIN_ISOLATION_WORKSPACE_FILES: u64 = 16;
pub const MAX_ISOLATION_WORKSPACE_FILES: u64 = 4096;
pub const MAX_ISOLATION_SECONDS: u64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetectionIsolationMode {
    #[default]
    Trusted,
    Isolated,
}

impl DetectionIsolationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trusted => "trusted",
            Self::Isolated => "isolated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DetectionIsolationLimits {
    pub cpu_seconds: u64,
    pub memory_bytes: u64,
    pub file_size_bytes: u64,
    pub open_files: u64,
    pub max_processes: u64,
    pub workspace_bytes: u64,
    pub max_workspace_files: u64,
}

impl Default for DetectionIsolationLimits {
    fn default() -> Self {
        Self {
            cpu_seconds: 300,
            memory_bytes: 1024 * 1024 * 1024,
            file_size_bytes: 32 * 1024 * 1024,
            open_files: 256,
            max_processes: 256,
            workspace_bytes: 64 * 1024 * 1024,
            max_workspace_files: 256,
        }
    }
}

impl DetectionIsolationLimits {
    pub fn validate(&self) -> Result<(), String> {
        if self.cpu_seconds == 0 || self.cpu_seconds > MAX_ISOLATION_SECONDS {
            return Err(format!(
                "sandbox CPU limit must be between 1 and {MAX_ISOLATION_SECONDS} seconds"
            ));
        }
        if !(MIN_ISOLATION_MEMORY_BYTES..=MAX_ISOLATION_MEMORY_BYTES).contains(&self.memory_bytes) {
            return Err(format!(
                "sandbox memory limit must be between {} and {} bytes",
                MIN_ISOLATION_MEMORY_BYTES, MAX_ISOLATION_MEMORY_BYTES
            ));
        }
        if !(MIN_ISOLATION_FILE_SIZE_BYTES..=MAX_ISOLATION_FILE_SIZE_BYTES)
            .contains(&self.file_size_bytes)
        {
            return Err(format!(
                "sandbox file size limit must be between {} and {} bytes",
                MIN_ISOLATION_FILE_SIZE_BYTES, MAX_ISOLATION_FILE_SIZE_BYTES
            ));
        }
        if !(MIN_ISOLATION_OPEN_FILES..=MAX_ISOLATION_OPEN_FILES).contains(&self.open_files) {
            return Err(format!(
                "sandbox open file limit must be between {MIN_ISOLATION_OPEN_FILES} and {MAX_ISOLATION_OPEN_FILES}"
            ));
        }
        if !(MIN_ISOLATION_PROCESSES..=MAX_ISOLATION_PROCESSES).contains(&self.max_processes) {
            return Err(format!(
                "sandbox process limit must be between {MIN_ISOLATION_PROCESSES} and {MAX_ISOLATION_PROCESSES}"
            ));
        }
        if !(MIN_ISOLATION_WORKSPACE_BYTES..=MAX_ISOLATION_WORKSPACE_BYTES)
            .contains(&self.workspace_bytes)
        {
            return Err(format!(
                "sandbox workspace byte limit must be between {} and {} bytes",
                MIN_ISOLATION_WORKSPACE_BYTES, MAX_ISOLATION_WORKSPACE_BYTES
            ));
        }
        if !(MIN_ISOLATION_WORKSPACE_FILES..=MAX_ISOLATION_WORKSPACE_FILES)
            .contains(&self.max_workspace_files)
        {
            return Err(format!(
                "sandbox workspace file limit must be between {MIN_ISOLATION_WORKSPACE_FILES} and {MAX_ISOLATION_WORKSPACE_FILES}"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DetectionExecutionProfile {
    pub isolation: String,
    pub mechanism: String,
    pub mechanism_version: String,
    pub resource_mechanism: String,
    pub resource_mechanism_version: String,
    pub profile: String,
    pub filesystem_model: String,
    pub network_model: String,
    pub private_tmp: bool,
    pub network_isolated: bool,
    pub wall_timeout_seconds: u64,
    pub resource_limits: DetectionIsolationLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectionRunOptions {
    pub timeout_seconds: u64,
    pub isolation: DetectionIsolationMode,
    pub limits: DetectionIsolationLimits,
}

impl Default for DetectionRunOptions {
    fn default() -> Self {
        Self {
            timeout_seconds: crate::detection::DEFAULT_DETECTION_TIMEOUT_SECONDS,
            isolation: DetectionIsolationMode::Trusted,
            limits: DetectionIsolationLimits::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct IsolationTools {
    pub bwrap: PathBuf,
    pub prlimit: PathBuf,
}

#[derive(Debug)]
pub(crate) struct IsolatedLaunch {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
}

pub(crate) struct IsolatedLaunchInput<'a> {
    pub tools: &'a IsolationTools,
    pub backend: &'a Path,
    pub work_host: &'a Path,
    pub tmp_host: &'a Path,
    pub input_host: &'a Path,
    pub rules_host: &'a Path,
    pub backend_inside: &'a Path,
    pub backend_args: &'a [OsString],
    pub limits: &'a DetectionIsolationLimits,
}

fn is_regular_executable(path: &Path) -> Option<PathBuf> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }
    if !metadata.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    fs::canonicalize(path).ok()
}

fn find_tool(name: &str, candidates: &[&str]) -> Result<PathBuf, String> {
    for candidate in candidates {
        if let Some(path) = is_regular_executable(Path::new(candidate)) {
            return Ok(path);
        }
    }
    Err(format!(
        "isolation unavailable: {name} was not found in trusted system paths"
    ))
}

pub(crate) fn discover_isolation_tools() -> Result<IsolationTools, String> {
    Ok(IsolationTools {
        bwrap: find_tool(
            "bubblewrap (bwrap)",
            &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"],
        )?,
        prlimit: find_tool(
            "prlimit (util-linux)",
            &["/usr/bin/prlimit", "/bin/prlimit", "/usr/local/bin/prlimit"],
        )?,
    })
}

#[cfg(test)]
pub(crate) fn validate_tool_at(path: &Path, label: &str) -> Result<PathBuf, String> {
    is_regular_executable(path)
        .ok_or_else(|| format!("isolation unavailable: {label} is not a regular executable"))
}

fn push_optional_ro_bind_file(
    args: &mut Vec<OsString>,
    source: &Path,
    dest: &str,
) -> Result<(), String> {
    match fs::symlink_metadata(source) {
        Ok(metadata) if metadata.is_file() => {
            args.push(OsString::from("--ro-bind"));
            args.push(source.as_os_str().to_os_string());
            args.push(OsString::from(dest));
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "cannot inspect optional sandbox host file: {error}"
        )),
    }
}

fn push_ro_bind_dir(args: &mut Vec<OsString>, source: &Path, dest: &str) -> Result<(), String> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("cannot inspect sandbox host directory: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(format!(
            "required sandbox host directory is not a plain directory: {source:?}"
        ));
    }
    args.push(OsString::from("--ro-bind"));
    args.push(source.as_os_str().to_os_string());
    args.push(OsString::from(dest));
    Ok(())
}

pub(crate) fn build_isolated_launch(
    input: IsolatedLaunchInput<'_>,
) -> Result<IsolatedLaunch, String> {
    input.limits.validate()?;
    let backend_metadata = fs::symlink_metadata(input.backend)
        .map_err(|error| format!("cannot inspect backend executable: {error}"))?;
    if backend_metadata.file_type().is_symlink() || !backend_metadata.is_file() {
        return Err("backend executable must be a canonical regular file".to_owned());
    }
    let backend_name = input
        .backend
        .file_name()
        .ok_or_else(|| "backend executable has no file name".to_owned())?;
    if input.backend_inside.parent() != Some(Path::new("/opt/zircolite")) {
        return Err("invalid sandbox backend path".to_owned());
    }
    let backend_parent = input
        .backend
        .parent()
        .ok_or_else(|| "backend executable has no parent directory".to_owned())?;

    let mut bwrap: Vec<OsString> = Vec::new();
    for flag in [
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
    ] {
        bwrap.push(OsString::from(flag));
    }

    // Minimal read-only runtime from the host system. Only the runtime directories
    // required by dynamically-linked executables are exposed; no host home, /tmp,
    // /var, /root, /run, /sys, /etc/ssl, or arbitrary mounts are visible.
    push_ro_bind_dir(&mut bwrap, Path::new("/usr/lib"), "/usr/lib")?;
    if Path::new("/usr/lib64").exists() {
        push_ro_bind_dir(&mut bwrap, Path::new("/usr/lib64"), "/usr/lib64")?;
        bwrap.push(OsString::from("--symlink"));
        bwrap.push(OsString::from("usr/lib64"));
        bwrap.push(OsString::from("/lib64"));
    }
    push_ro_bind_dir(&mut bwrap, Path::new("/usr/bin"), "/usr/bin")?;
    for (target, link) in [("usr/bin", "/bin"), ("usr/lib", "/lib")] {
        bwrap.push(OsString::from("--symlink"));
        bwrap.push(OsString::from(target));
        bwrap.push(OsString::from(link));
    }
    for file in ["/etc/ld.so.cache", "/etc/passwd", "/etc/group"] {
        push_optional_ro_bind_file(&mut bwrap, Path::new(file), file)?;
    }
    bwrap.push(OsString::from("--ro-bind"));
    bwrap.push(input.tools.prlimit.as_os_str().to_os_string());
    bwrap.push(OsString::from("/opt/aegis-tools/prlimit"));
    bwrap.push(OsString::from("--proc"));
    bwrap.push(OsString::from("/proc"));
    bwrap.push(OsString::from("--dev"));
    bwrap.push(OsString::from("/dev"));

    bwrap.push(OsString::from("--bind"));
    bwrap.push(input.work_host.as_os_str().to_os_string());
    bwrap.push(OsString::from("/work"));
    bwrap.push(OsString::from("--bind"));
    bwrap.push(input.tmp_host.as_os_str().to_os_string());
    bwrap.push(OsString::from("/tmp"));
    bwrap.push(OsString::from("--ro-bind"));
    bwrap.push(input.input_host.as_os_str().to_os_string());
    bwrap.push(OsString::from("/input/input.jsonl"));
    bwrap.push(OsString::from("--ro-bind"));
    bwrap.push(input.rules_host.as_os_str().to_os_string());
    bwrap.push(OsString::from("/input/rules.yml"));

    // Expose only the backend executable and its optional Zircolite `_internal`
    // runtime directory. Never mount the backend's entire parent directory.
    let inside_backend = Path::new("/opt/zircolite").join(backend_name);
    if inside_backend != input.backend_inside {
        return Err("invalid sandbox backend path".to_owned());
    }
    bwrap.push(OsString::from("--ro-bind"));
    bwrap.push(input.backend.as_os_str().to_os_string());
    bwrap.push(inside_backend.as_os_str().to_os_string());
    let internal = backend_parent.join("_internal");
    match fs::symlink_metadata(&internal) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err("backend _internal runtime path must be a plain directory".to_owned());
            }
            bwrap.push(OsString::from("--ro-bind"));
            bwrap.push(internal.as_os_str().to_os_string());
            bwrap.push(OsString::from("/opt/zircolite/_internal"));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot inspect backend _internal runtime path: {error}"
            ));
        }
    }

    bwrap.push(OsString::from("--chdir"));
    bwrap.push(OsString::from("/work"));
    bwrap.push(OsString::from("--clearenv"));
    for (key, value) in [
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/work"),
        ("TMPDIR", "/tmp"),
        ("TZ", "UTC"),
        ("LANG", "C"),
        ("LC_ALL", "C"),
        ("PYTHONHASHSEED", "0"),
        ("PYTHONDONTWRITEBYTECODE", "1"),
    ] {
        bwrap.push(OsString::from("--setenv"));
        bwrap.push(OsString::from(key));
        bwrap.push(OsString::from(value));
    }
    // Apply RLIMIT_NPROC inside the already-created user/PID namespace: setting
    // a low RLIMIT_NPROC before bwrap creates its user namespace makes namespace
    // creation fail with EAGAIN on unprivileged hosts.
    bwrap.push(OsString::from("--"));
    bwrap.push(OsString::from("/opt/aegis-tools/prlimit"));
    bwrap.push(OsString::from(format!(
        "--nproc={}",
        input.limits.max_processes
    )));
    bwrap.push(OsString::from("--"));
    bwrap.push(input.backend_inside.as_os_str().to_os_string());
    for arg in input.backend_args {
        bwrap.push(arg.clone());
    }

    let mut args = Vec::new();
    args.push(OsString::from(format!(
        "--as={}",
        input.limits.memory_bytes
    )));
    args.push(OsString::from(format!(
        "--cpu={}",
        input.limits.cpu_seconds
    )));
    args.push(OsString::from(format!(
        "--fsize={}",
        input.limits.file_size_bytes
    )));
    args.push(OsString::from(format!(
        "--nofile={}",
        input.limits.open_files
    )));
    args.push(OsString::from("--core=0"));
    args.push(OsString::from("--"));
    args.push(input.tools.bwrap.as_os_str().to_os_string());
    args.extend(bwrap);

    Ok(IsolatedLaunch {
        executable: input.tools.prlimit.clone(),
        args,
    })
}

pub(crate) fn parse_tool_versions(
    bwrap_output: &str,
    prlimit_output: &str,
) -> Result<(String, String), String> {
    let bwrap_line = single_version_line(bwrap_output, "bubblewrap")?;
    let bwrap_version = bwrap_line
        .strip_prefix("bubblewrap ")
        .ok_or_else(|| "unexpected bubblewrap version output".to_owned())?
        .trim()
        .to_owned();
    if bwrap_version != SUPPORTED_BWRAP_VERSION {
        return Err(format!(
            "unsupported bubblewrap version; tested version is {SUPPORTED_BWRAP_VERSION}"
        ));
    }
    let prlimit_line = single_version_line(prlimit_output, "prlimit")?;
    let prlimit_version = prlimit_line
        .strip_prefix("prlimit from ")
        .ok_or_else(|| "unexpected prlimit version output".to_owned())?
        .trim()
        .to_owned();
    if prlimit_version != SUPPORTED_PRLIMIT_VERSION {
        return Err(format!(
            "unsupported prlimit version; tested version is {SUPPORTED_PRLIMIT_VERSION}"
        ));
    }
    Ok((bwrap_version, prlimit_version))
}

fn single_version_line<'a>(output: &'a str, tool: &str) -> Result<&'a str, String> {
    let mut lines = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let line = lines
        .next()
        .ok_or_else(|| format!("{tool} --version produced no output"))?;
    if lines.next().is_some() || line.len() > 128 {
        return Err(format!("{tool} --version output is ambiguous"));
    }
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_non_executable_isolation_tools_fail_closed() {
        let error = discover_tool_for_test("/nonexistent/bwrap");
        assert!(error.unwrap_err().contains("isolation unavailable"));
    }

    fn discover_tool_for_test(path: &str) -> Result<PathBuf, String> {
        validate_tool_at(Path::new(path), "test tool")
    }

    #[test]
    fn limits_are_bounded_and_validated() {
        let limits = DetectionIsolationLimits::default();
        assert!(limits.validate().is_ok());
        let mut bad = limits;
        bad.memory_bytes = MIN_ISOLATION_MEMORY_BYTES - 1;
        assert!(bad.validate().is_err());
        let mut bad = limits;
        bad.cpu_seconds = 0;
        assert!(bad.validate().is_err());
        let mut bad = limits;
        bad.max_workspace_files = MAX_ISOLATION_WORKSPACE_FILES + 1;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn tool_version_parsing_is_exact_and_rejects_ambiguous_output() {
        assert_eq!(
            parse_tool_versions("bubblewrap 0.9.0\n", "prlimit from util-linux 2.39.3\n").unwrap(),
            ("0.9.0".to_owned(), "util-linux 2.39.3".to_owned())
        );
        assert!(parse_tool_versions("not bwrap 9\n", "prlimit from util-linux 2.39.3\n").is_err());
        assert!(
            parse_tool_versions(
                "bubblewrap 0.9.0\nextra\n",
                "prlimit from util-linux 2.39.3\n"
            )
            .is_err()
        );
        assert!(parse_tool_versions("bubblewrap 0.9.0\n", "mystery\n").is_err());
    }

    #[test]
    fn unsupported_tool_versions_are_rejected() {
        assert!(
            parse_tool_versions("bubblewrap 9.9.9\n", "prlimit from util-linux 2.39.3\n").is_err()
        );
        assert!(
            parse_tool_versions("bubblewrap 0.9.0\n", "prlimit from util-linux 2.40.0\n").is_err()
        );
    }
}
