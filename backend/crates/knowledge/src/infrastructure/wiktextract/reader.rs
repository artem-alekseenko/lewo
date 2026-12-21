//! Streaming reader for the gzip JSON-lines snapshot (feature ADR 0001, research R1).
//!
//! The file is decompressed as a stream with `flate2` (pure-Rust `miniz_oxide`
//! backend), so no uncompressed copy is written to disk. SHA-256 is computed over
//! the compressed bytes, which is the artifact the operator pins. A line longer
//! than [`MAX_LINE_BYTES`] is rejected without buffering it whole.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read};

use flate2::read::MultiGzDecoder;
use sha2::{Digest as _, Sha256};

use super::model::{MalformedLine, WiktextractLine, parse_line};

/// Largest accepted line, without its line terminator: 16 MiB (spec input validation).
/// The longest line of the 2026-10-01 dump has 3,648,186 bytes.
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Reading the snapshot failed. `line` is the 1-based line number.
#[derive(Debug)]
pub enum SnapshotReadError {
    Io(io::Error),
    LineTooLong { line: u64 },
    NotUtf8 { line: u64 },
    Malformed { line: u64, source: MalformedLine },
}

impl fmt::Display for SnapshotReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "snapshot read failed: {error}"),
            Self::LineTooLong { line } => {
                write!(f, "snapshot line {line} exceeds {MAX_LINE_BYTES} bytes")
            }
            Self::NotUtf8 { line } => write!(f, "snapshot line {line} is not UTF-8"),
            Self::Malformed { line, source } => write!(f, "snapshot line {line}: {source}"),
        }
    }
}

impl std::error::Error for SnapshotReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Malformed { source, .. } => Some(source),
            Self::LineTooLong { .. } | Self::NotUtf8 { .. } => None,
        }
    }
}

impl From<io::Error> for SnapshotReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Hashes every compressed byte as it is pulled from the source.
struct HashingReader<R> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.hasher.update(&buf[..read]);
        Ok(read)
    }
}

/// Reads Wiktextract lines one at a time from a gzip JSON-lines source.
pub struct SnapshotReader<R: Read> {
    lines: BufReader<MultiGzDecoder<HashingReader<R>>>,
    buffer: Vec<u8>,
    line_number: u64,
}

impl<R: Read> SnapshotReader<R> {
    /// Wraps the compressed source, for example an opened `.jsonl.gz` file.
    pub fn new(compressed: R) -> Self {
        let hashing = HashingReader {
            inner: compressed,
            hasher: Sha256::new(),
        };
        Self {
            lines: BufReader::new(MultiGzDecoder::new(hashing)),
            buffer: Vec::new(),
            line_number: 0,
        }
    }

    /// Returns the next decoded line, or `None` at the end of the stream.
    pub fn next_line(&mut self) -> Result<Option<WiktextractLine>, SnapshotReadError> {
        self.buffer.clear();
        // One byte over the limit is enough to detect an oversized line.
        let limit = (MAX_LINE_BYTES + 1) as u64;
        let read = (&mut self.lines)
            .take(limit)
            .read_until(b'\n', &mut self.buffer)?;
        if read == 0 {
            return Ok(None);
        }
        self.line_number += 1;
        let line = self.line_number;
        if self.buffer.last() == Some(&b'\n') {
            self.buffer.pop();
        }
        if self.buffer.len() > MAX_LINE_BYTES {
            return Err(SnapshotReadError::LineTooLong { line });
        }
        let text =
            std::str::from_utf8(&self.buffer).map_err(|_| SnapshotReadError::NotUtf8 { line })?;
        parse_line(text)
            .map(Some)
            .map_err(|source| SnapshotReadError::Malformed { line, source })
    }

    /// Consumes any unread compressed bytes and returns the lowercase hex SHA-256
    /// of the whole compressed source.
    pub fn finish(self) -> Result<String, SnapshotReadError> {
        let mut decoder = self.lines.into_inner();
        io::copy(decoder.get_mut(), &mut io::sink())?;
        let digest = decoder.into_inner().hasher.finalize();
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use sha2::{Digest as _, Sha256};

    use super::{MAX_LINE_BYTES, SnapshotReadError, SnapshotReader};

    fn gzip(text: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(text).expect("write gzip");
        encoder.finish().expect("finish gzip")
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn reads_lines_and_digests_compressed_bytes() {
        let compressed = gzip(b"{\"word\":\"dog\"}\n{\"word\":\"cat\"}\n");
        let mut reader = SnapshotReader::new(compressed.as_slice());
        let first = reader.next_line().expect("line 1").expect("some");
        let second = reader.next_line().expect("line 2").expect("some");
        assert_eq!(first.word.as_deref(), Some("dog"));
        assert_eq!(second.word.as_deref(), Some("cat"));
        assert!(reader.next_line().expect("eof").is_none());
        assert_eq!(reader.finish().expect("digest"), sha256_hex(&compressed));
    }

    #[test]
    fn rejects_a_line_over_the_limit() {
        let mut text = b"{\"word\":\"dog\"}\n\"".to_vec();
        text.extend(std::iter::repeat_n(b'a', MAX_LINE_BYTES));
        text.extend_from_slice(b"\"\n");
        let compressed = gzip(&text);
        let mut reader = SnapshotReader::new(compressed.as_slice());
        assert!(reader.next_line().expect("line 1").is_some());
        assert!(matches!(
            reader.next_line(),
            Err(SnapshotReadError::LineTooLong { line: 2 })
        ));
    }

    #[test]
    fn reports_malformed_line_with_its_number() {
        let compressed = gzip(b"{\"word\":\"dog\"}\n{\"word\":\n");
        let mut reader = SnapshotReader::new(compressed.as_slice());
        assert!(reader.next_line().expect("line 1").is_some());
        assert!(matches!(
            reader.next_line(),
            Err(SnapshotReadError::Malformed { line: 2, .. })
        ));
    }
}
