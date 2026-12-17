use aegisrange::experiment_contract::{JsonValue, canonicalize_json_value, parse_json_value};
use aegisrange::hashing::{capture_pipeline_bundle_hash, capture_pipeline_bundle_id};
use std::fs::File;
use std::io::{self, Read, Write};

const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;

fn fail(message: &str) -> ! {
    eprintln!("capture_pipeline_bundle_seal: {message}");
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        fail("usage: capture_pipeline_bundle_seal <BUNDLE_BODY_JSON> <OUTPUT_JSON>");
    }
    let input_path = std::path::Path::new(&args[1]);
    let output_path = std::path::Path::new(&args[2]);
    let file = open_input_nonblocking(input_path).unwrap_or_else(|error| {
        fail(&format!("cannot open input: {error}"));
    });
    let metadata = file.metadata().unwrap_or_else(|error| {
        fail(&format!("cannot inspect opened input: {error}"));
    });
    if !metadata.is_file() {
        fail("input is not a regular file");
    }
    if metadata.len() > MAX_INPUT_BYTES {
        fail("input exceeds maximum bundle size");
    }
    let mut input = Vec::new();
    file.take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut input)
        .unwrap_or_else(|error| fail(&format!("cannot read input: {error}")));
    if input.len() as u64 > MAX_INPUT_BYTES {
        fail("input exceeds maximum bundle size");
    }
    let parsed = parse_json_value(&input)
        .unwrap_or_else(|error| fail(&format!("invalid input JSON: {error}")));
    let mut object = parsed
        .as_object()
        .cloned()
        .unwrap_or_else(|| fail("bundle root must be an object"));
    object.remove("bundle_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(object.clone()))
        .unwrap_or_else(|error| fail(&format!("cannot canonicalize input: {error}")));
    let bundle_hash = capture_pipeline_bundle_hash(&canonical_body);
    let bundle_id = capture_pipeline_bundle_id(&bundle_hash);
    object.insert("bundle_id".to_owned(), JsonValue::String(bundle_id.clone()));
    let output = canonicalize_json_value(&JsonValue::Object(object))
        .unwrap_or_else(|error| fail(&format!("cannot serialize sealed bundle: {error}")));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output_path)
        .unwrap_or_else(|error| {
            fail(&format!(
                "cannot create output (refusing overwrite): {error}"
            ))
        });
    file.write_all(&output)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .unwrap_or_else(|error| fail(&format!("cannot write output: {error}")));
    println!("{bundle_id}");
}
