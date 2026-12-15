use serde::Serialize;
use std::io::{self, BufRead, BufReader, Read};

pub const DEFAULT_MAX_FILE_BYTES: u64 = 268_435_456;
pub const DEFAULT_MAX_RECORD_BYTES: u64 = 1_048_576;
pub const DEFAULT_MAX_RECORDS: u64 = 100_000;
pub const DEFAULT_READ_BUFFER_BYTES: usize = 65_536;

/// Byte-level limits for streaming JSONL framing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonlLimits {
    /// Maximum bytes in the whole file, including terminators and empty lines.
    pub max_file_bytes: u64,
    /// Maximum bytes in one record payload, excluding its terminator.
    pub max_record_bytes: u64,
    /// Maximum non-empty records emitted. Empty lines do not count.
    pub max_records: u64,
    /// Capacity of the reader's internal byte buffer.
    pub read_buffer_bytes: usize,
}

impl Default for JsonlLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_record_bytes: DEFAULT_MAX_RECORD_BYTES,
            max_records: DEFAULT_MAX_RECORDS,
            read_buffer_bytes: DEFAULT_READ_BUFFER_BYTES,
        }
    }
}

/// Terminator bytes that framed a JSONL record. The terminator is not payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Terminator {
    Lf,
    CrLf,
    None,
}

impl Terminator {
    pub const fn len(self) -> u64 {
        match self {
            Self::Lf => 1,
            Self::CrLf => 2,
            Self::None => 0,
        }
    }

    pub const fn is_empty(self) -> bool {
        matches!(self, Self::None)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::None => "NONE",
        }
    }

    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
            Self::None => b"",
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Lf => 1,
            Self::CrLf => 2,
        }
    }

    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::None),
            1 => Some(Self::Lf),
            2 => Some(Self::CrLf),
            _ => None,
        }
    }
}

/// One non-empty JSONL record with its exact payload and framing metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    payload: Vec<u8>,
    payload_start: u64,
    terminator: Terminator,
    line_number: u64,
    record_index: u64,
}

impl RawRecord {
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn into_payload(self) -> Vec<u8> {
        self.payload
    }

    pub fn payload_start(&self) -> u64 {
        self.payload_start
    }

    /// Payload length in bytes. It never includes terminator bytes.
    pub fn payload_len(&self) -> u64 {
        self.payload.len() as u64
    }

    /// Exclusive end offset of the payload (`payload_start + payload_len`).
    pub fn payload_end(&self) -> u64 {
        self.payload_start + self.payload_len()
    }

    pub fn terminator(&self) -> Terminator {
        self.terminator
    }

    pub fn terminator_len(&self) -> u64 {
        self.terminator.len()
    }

    /// Offset immediately after the terminator, or `payload_end` for `NONE`.
    pub fn next_offset(&self) -> u64 {
        self.payload_end() + self.terminator_len()
    }

    /// Physical line (1-based), counting empty lines.
    pub fn line_number(&self) -> u64 {
        self.line_number
    }

    /// Non-empty record ordinal (0-based), excluding empty lines.
    pub fn record_index(&self) -> u64 {
        self.record_index
    }

    /// The reader-assigned sequence for this record (0-based).
    pub fn reader_sequence(&self) -> u64 {
        self.record_index
    }
}

/// An empty physical line. It is not a record, but its framing is observable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmptyLine {
    payload_start: u64,
    next_offset: u64,
    terminator: Terminator,
    line_number: u64,
}

impl EmptyLine {
    pub fn payload_start(&self) -> u64 {
        self.payload_start
    }

    pub fn next_offset(&self) -> u64 {
        self.next_offset
    }

    pub fn terminator(&self) -> Terminator {
        self.terminator
    }

    pub fn line_number(&self) -> u64 {
        self.line_number
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Record(RawRecord),
    EmptyLine(EmptyLine),
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("I/O error while reading dataset at byte {offset}: {source}")]
    Io {
        offset: u64,
        #[source]
        source: io::Error,
    },

    #[error("record at byte {offset} (line {line_number}) exceeds the limit of {limit} bytes")]
    RecordTooLarge {
        offset: u64,
        limit: u64,
        line_number: u64,
        record_index: u64,
        bytes_seen: u64,
    },

    #[error("dataset exceeds the limit of {limit} bytes")]
    DatasetTooLarge { limit: u64 },

    #[error("dataset exceeds the limit of {limit} records")]
    TooManyRecords { limit: u64 },
}

impl FrameError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "READ_IO_ERROR",
            Self::RecordTooLarge { .. } => "RECORD_TOO_LARGE",
            Self::DatasetTooLarge { .. } => "DATASET_TOO_LARGE",
            Self::TooManyRecords { .. } => "DATASET_TOO_MANY_RECORDS",
        }
    }
}

/// Streaming byte-oriented JSONL reader.
///
/// It reads through a bounded `BufReader`, never decodes UTF-8 and never
/// reserializes JSON. Memory is O(max_record_bytes + read_buffer_bytes).
pub struct JsonlReader<R: Read> {
    inner: BufReader<R>,
    limits: JsonlLimits,
    offset: u64,
    line_number: u64,
    record_index: u64,
    finished: bool,
}

impl<R: Read> JsonlReader<R> {
    pub fn new(inner: R, limits: JsonlLimits) -> Self {
        Self::with_start(inner, limits, 0, 1, 0)
    }

    /// Creates a reader whose byte, line and record counters start at the
    /// supplied checkpoint. The caller must position the underlying reader at
    /// `offset`; this constructor never seeks.
    pub fn with_start(
        inner: R,
        limits: JsonlLimits,
        offset: u64,
        line_number: u64,
        record_index: u64,
    ) -> Self {
        let capacity = limits.read_buffer_bytes.max(1);
        Self {
            inner: BufReader::with_capacity(capacity, inner),
            limits,
            offset,
            line_number: line_number.max(1),
            record_index,
            finished: false,
        }
    }

    pub fn limits(&self) -> JsonlLimits {
        self.limits
    }

    pub fn bytes_consumed(&self) -> u64 {
        self.offset
    }

    #[allow(clippy::too_many_lines)]
    pub fn next_frame(&mut self) -> Result<Option<Frame>, FrameError> {
        if self.finished {
            return Ok(None);
        }

        let payload_start = self.offset;
        let line_number = self.line_number;
        let record_index = self.record_index;
        let max_payload = usize::try_from(self.limits.max_record_bytes).unwrap_or(usize::MAX);
        let mut payload = Vec::new();

        loop {
            let buffer = match self.inner.fill_buf() {
                Ok(buffer) => buffer,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(source) => {
                    return Err(FrameError::Io {
                        offset: self.offset,
                        source,
                    });
                }
            };

            if buffer.is_empty() {
                self.finished = true;
                if payload.is_empty() {
                    return Ok(None);
                }
                if payload.len() > max_payload {
                    return Err(FrameError::RecordTooLarge {
                        offset: payload_start,
                        limit: self.limits.max_record_bytes,
                        line_number,
                        record_index,
                        bytes_seen: payload.len() as u64,
                    });
                }
                return self.finish_record(
                    payload,
                    payload_start,
                    line_number,
                    record_index,
                    Terminator::None,
                );
            }

            let lf_index = buffer.iter().position(|&byte| byte == b'\n');
            let consumed = lf_index.map_or(buffer.len(), |index| index + 1);
            let segment_end = lf_index.unwrap_or(buffer.len());
            let Some(new_offset) = self.offset.checked_add(consumed as u64) else {
                return Err(FrameError::DatasetTooLarge {
                    limit: self.limits.max_file_bytes,
                });
            };
            if new_offset > self.limits.max_file_bytes {
                return Err(FrameError::DatasetTooLarge {
                    limit: self.limits.max_file_bytes,
                });
            }

            let incoming = &buffer[..segment_end];
            let projected = payload.len().saturating_add(incoming.len());
            // One extra byte is allowed while reading in case it is the CR of
            // a CRLF terminator; it is removed and re-checked once LF is seen.
            if projected > max_payload.saturating_add(1) {
                return Err(FrameError::RecordTooLarge {
                    offset: payload_start,
                    limit: self.limits.max_record_bytes,
                    line_number,
                    record_index,
                    bytes_seen: projected as u64,
                });
            }
            payload.extend_from_slice(incoming);
            self.inner.consume(consumed);
            self.offset = new_offset;

            if lf_index.is_some() {
                let terminator = if payload.last() == Some(&b'\r') {
                    payload.pop();
                    Terminator::CrLf
                } else {
                    Terminator::Lf
                };
                if payload.len() > max_payload {
                    return Err(FrameError::RecordTooLarge {
                        offset: payload_start,
                        limit: self.limits.max_record_bytes,
                        line_number,
                        record_index,
                        bytes_seen: payload.len() as u64,
                    });
                }
                self.line_number = line_number.saturating_add(1);
                if payload.is_empty() {
                    return Ok(Some(Frame::EmptyLine(EmptyLine {
                        payload_start,
                        next_offset: new_offset,
                        terminator,
                        line_number,
                    })));
                }
                return self.finish_record(
                    payload,
                    payload_start,
                    line_number,
                    record_index,
                    terminator,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_record(
        &mut self,
        payload: Vec<u8>,
        payload_start: u64,
        line_number: u64,
        record_index: u64,
        terminator: Terminator,
    ) -> Result<Option<Frame>, FrameError> {
        if record_index >= self.limits.max_records {
            return Err(FrameError::TooManyRecords {
                limit: self.limits.max_records,
            });
        }
        self.record_index = record_index.saturating_add(1);
        Ok(Some(Frame::Record(RawRecord {
            payload,
            payload_start,
            terminator,
            line_number,
            record_index,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Failing;
    impl Read for Failing {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk failure"))
        }
    }

    #[test]
    fn io_error_has_read_code_and_offset() {
        let mut reader = JsonlReader::new(Failing, JsonlLimits::default());
        let error = reader.next_frame().expect_err("I/O must fail");
        assert_eq!(error.code(), "READ_IO_ERROR");
        assert!(matches!(error, FrameError::Io { offset: 0, .. }));
    }

    #[test]
    fn interrupted_reads_are_retried() {
        struct InterruptThenEof {
            interrupted: bool,
        }
        impl Read for InterruptThenEof {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                if self.interrupted {
                    Ok(0)
                } else {
                    self.interrupted = true;
                    Err(io::Error::new(io::ErrorKind::Interrupted, "retry"))
                }
            }
        }
        let mut reader = JsonlReader::new(
            InterruptThenEof { interrupted: false },
            JsonlLimits::default(),
        );
        assert!(reader.next_frame().expect("retry").is_none());
    }

    #[test]
    fn zero_buffer_capacity_is_safe() {
        let limits = JsonlLimits {
            read_buffer_bytes: 0,
            ..JsonlLimits::default()
        };
        let mut reader = JsonlReader::new(&b"a\n"[..], limits);
        assert!(matches!(
            reader.next_frame().expect("frame"),
            Some(Frame::Record(_))
        ));
    }
}
