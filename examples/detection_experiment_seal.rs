use aegisrange::experiment_contract::{JsonValue, canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{
    detection_experiment_hash, detection_experiment_id, detection_ruleset_hash,
};
use std::fs::File;
use std::io::{self, Read, Write};

const MAX_INPUT_BYTES: u64 = 65_536;

fn fail(message: &str) -> ! {
    eprintln!("detection_experiment_seal: {message}");
    std::process::exit(1);
}

fn open_input_nonblocking(path: &std::path::Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        let fd = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(File::from(fd))
    }
    #[cfg(not(unix))]
    {
        File::open(path)
    }
}

fn read_bounded(path: &std::path::Path, max: u64) -> Vec<u8> {
    let file = open_input_nonblocking(path)
        .unwrap_or_else(|error| fail(&format!("cannot open input: {error}")));
    let metadata = file
        .metadata()
        .unwrap_or_else(|error| fail(&format!("cannot inspect opened input: {error}")));
    if !metadata.is_file() {
        fail("input is not a regular file");
    }
    if metadata.len() > max {
        fail("input exceeds maximum size");
    }
    let mut input = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut input)
        .unwrap_or_else(|error| fail(&format!("cannot read input: {error}")));
    if input.len() as u64 > max {
        fail("input exceeds maximum size");
    }
    input
}

fn write_new(path: &std::path::Path, bytes: &[u8]) {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap_or_else(|error| {
            fail(&format!(
                "cannot create output (refusing overwrite): {error}"
            ))
        });
    file.write_all(bytes)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .unwrap_or_else(|error| fail(&format!("cannot write output: {error}")));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "ruleset" {
        let input = read_bounded(std::path::Path::new(&args[2]), 1_048_576);
        println!("{}", detection_ruleset_hash(&input));
        return;
    }
    if args.len() != 4 || args[1] != "experiment" {
        fail(
            "usage: detection_experiment_seal ruleset <RULESET> | experiment <BODY_JSON> <OUTPUT_JSON>",
        );
    }
    let input = read_bounded(std::path::Path::new(&args[2]), MAX_INPUT_BYTES);
    let parsed = parse_json_value(&input)
        .unwrap_or_else(|error| fail(&format!("invalid input JSON: {error}")));
    let mut object = parsed
        .as_object()
        .cloned()
        .unwrap_or_else(|| fail("experiment root must be an object"));
    object.remove("experiment_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(object.clone()))
        .unwrap_or_else(|error| fail(&format!("cannot canonicalize input: {error}")));
    let experiment_hash = detection_experiment_hash(&canonical_body);
    let experiment_id = detection_experiment_id(&experiment_hash);
    object.insert(
        "experiment_id".to_owned(),
        JsonValue::String(experiment_id.clone()),
    );
    let output = canonicalize_json_value(&JsonValue::Object(object))
        .unwrap_or_else(|error| fail(&format!("cannot serialize sealed experiment: {error}")));
    write_new(std::path::Path::new(&args[3]), &output);
    println!("{experiment_id}");
}
