//! Streaming readers of the original frequency source files (feature 020,
//! contracts/README.md "Source files", research.md R4 and R6, FM-001).
//!
//! [`WordfreqReader`] reads `large_en.msgpack.gz` of Wordfreq 3.1.1: gzip, then one
//! MessagePack array whose first element is the header map
//! `{"format": "cB", "version": 1}` and whose element `1 + i` is the list of forms
//! of `-i` centibels, so Zipf = 9 - i/100. Only the MessagePack subset of that
//! format is decoded (arrays, maps, strings, small unsigned integers); any other
//! type is an error. SHA-256 is computed over the compressed bytes, the artifact
//! the operator pins with `--sha256`.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read};

use flate2::read::MultiGzDecoder;
use sha2::{Digest as _, Sha256};

use crate::domain::frequency::Zipf;

/// Longest accepted string: 64 KiB (contracts/README.md limits).
pub const MAX_STRING_BYTES: usize = 64 * 1024;

/// Most frequency lists: list `i` has Zipf `9 - i/100`, which must stay at or above 0.01.
pub const MAX_LISTS: u32 = 900;

/// A MessagePack value kind of the `cB` subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Array,
    Map,
    String,
    Integer,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Array => "array",
            Self::Map => "map",
            Self::String => "string",
            Self::Integer => "integer",
        })
    }
}

/// Reading the Wordfreq file failed. `offset` is the byte offset in the
/// decompressed stream where the offending value starts.
#[derive(Debug)]
pub enum WordfreqError {
    Io(io::Error),
    /// The stream ended inside the MessagePack structure.
    Truncated,
    /// The top level is not an array that starts with `{"format": "cB", "version": 1}`.
    BadHeader,
    /// The top-level array holds more than [`MAX_LISTS`] lists.
    TooManyLists {
        lists: u32,
    },
    /// A MessagePack type outside the `cB` subset.
    UnknownType {
        offset: u64,
        marker: u8,
    },
    /// A known type where another one is required.
    UnexpectedType {
        offset: u64,
        expected: Kind,
        found: Kind,
    },
    /// A string longer than [`MAX_STRING_BYTES`].
    StringTooLong {
        offset: u64,
        length: u64,
    },
    /// A string that is not UTF-8.
    NotUtf8 {
        offset: u64,
    },
    /// Bytes after the top-level array.
    TrailingData,
}

impl fmt::Display for WordfreqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "wordfreq read failed: {error}"),
            Self::Truncated => f.write_str("wordfreq file is truncated"),
            Self::BadHeader => {
                f.write_str("wordfreq header is not {\"format\": \"cB\", \"version\": 1}")
            }
            Self::TooManyLists { lists } => {
                write!(f, "wordfreq file has {lists} lists, at most {MAX_LISTS}")
            }
            Self::UnknownType { offset, marker } => {
                write!(f, "wordfreq byte {offset}: unknown type 0x{marker:02x}")
            }
            Self::UnexpectedType {
                offset,
                expected,
                found,
            } => write!(
                f,
                "wordfreq byte {offset}: expected {expected}, found {found}"
            ),
            Self::StringTooLong { offset, length } => write!(
                f,
                "wordfreq byte {offset}: string of {length} bytes exceeds {MAX_STRING_BYTES}"
            ),
            Self::NotUtf8 { offset } => write!(f, "wordfreq byte {offset}: string is not UTF-8"),
            Self::TrailingData => f.write_str("wordfreq file has data after the lists"),
        }
    }
}

impl std::error::Error for WordfreqError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for WordfreqError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(error)
        }
    }
}

/// One Wordfreq form with its Zipf value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordfreqForm {
    pub form: String,
    pub zipf: Zipf,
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

/// A decoded value header: the kind and its length or integer value.
enum Head {
    Array(u32),
    Map(u32),
    String(u32),
    Integer(u64),
}

impl Head {
    const fn kind(&self) -> Kind {
        match self {
            Self::Array(_) => Kind::Array,
            Self::Map(_) => Kind::Map,
            Self::String(_) => Kind::String,
            Self::Integer(_) => Kind::Integer,
        }
    }
}

/// Reads Wordfreq forms one at a time from the gzip `cB` file.
pub struct WordfreqReader<R: Read> {
    stream: BufReader<MultiGzDecoder<HashingReader<R>>>,
    offset: u64,
    lists: u32,
    next_list: u32,
    current_zipf: Zipf,
    left_in_list: u32,
}

impl<R: Read> WordfreqReader<R> {
    /// Wraps the compressed source and checks the header.
    pub fn new(compressed: R) -> Result<Self, WordfreqError> {
        let hashing = HashingReader {
            inner: compressed,
            hasher: Sha256::new(),
        };
        let mut reader = Self {
            stream: BufReader::new(MultiGzDecoder::new(hashing)),
            offset: 0,
            lists: 0,
            next_list: 0,
            current_zipf: Zipf::MAX,
            left_in_list: 0,
        };
        let elements = match reader.read_head()? {
            Head::Array(elements) if elements >= 1 => elements,
            _ => return Err(WordfreqError::BadHeader),
        };
        reader.read_header()?;
        reader.lists = elements - 1;
        if reader.lists > MAX_LISTS {
            return Err(WordfreqError::TooManyLists {
                lists: reader.lists,
            });
        }
        Ok(reader)
    }

    /// Returns the next form, or `None` after the last list.
    pub fn next_form(&mut self) -> Result<Option<WordfreqForm>, WordfreqError> {
        while self.left_in_list == 0 {
            if self.next_list == self.lists {
                return Ok(None);
            }
            self.left_in_list = self.expect_array()?;
            // `next_list < lists <= MAX_LISTS`, so list `next_list` has Zipf 0.01 to 9.00.
            self.current_zipf = u16::try_from(MAX_LISTS - self.next_list)
                .ok()
                .and_then(Zipf::from_hundredths)
                .ok_or(WordfreqError::TooManyLists { lists: self.lists })?;
            self.next_list += 1;
        }
        let form = self.expect_string()?;
        self.left_in_list -= 1;
        Ok(Some(WordfreqForm {
            form,
            zipf: self.current_zipf,
        }))
    }

    /// Reads and checks any remaining forms, rejects trailing bytes and returns
    /// the lowercase hex SHA-256 of the whole compressed source.
    pub fn finish(mut self) -> Result<String, WordfreqError> {
        while self.next_form()?.is_some() {}
        if !self.stream.fill_buf()?.is_empty() {
            return Err(WordfreqError::TrailingData);
        }
        let mut decoder = self.stream.into_inner();
        io::copy(decoder.get_mut(), &mut io::sink())?;
        let digest = decoder.into_inner().hasher.finalize();
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    fn read_header(&mut self) -> Result<(), WordfreqError> {
        let Head::Map(2) = self.read_head()? else {
            return Err(WordfreqError::BadHeader);
        };
        let mut format_ok = false;
        let mut version_ok = false;
        for _ in 0..2 {
            let key = self.header_string()?;
            match key.as_str() {
                "format" => format_ok = self.header_string()? == "cB",
                "version" => version_ok = matches!(self.read_head()?, Head::Integer(1)),
                _ => return Err(WordfreqError::BadHeader),
            }
        }
        if format_ok && version_ok {
            Ok(())
        } else {
            Err(WordfreqError::BadHeader)
        }
    }

    fn header_string(&mut self) -> Result<String, WordfreqError> {
        let offset = self.offset;
        match self.read_head()? {
            Head::String(length) => self.read_string_body(offset, length),
            _ => Err(WordfreqError::BadHeader),
        }
    }

    fn expect_array(&mut self) -> Result<u32, WordfreqError> {
        let offset = self.offset;
        match self.read_head()? {
            Head::Array(length) => Ok(length),
            other => Err(WordfreqError::UnexpectedType {
                offset,
                expected: Kind::Array,
                found: other.kind(),
            }),
        }
    }

    fn expect_string(&mut self) -> Result<String, WordfreqError> {
        let offset = self.offset;
        match self.read_head()? {
            Head::String(length) => self.read_string_body(offset, length),
            other => Err(WordfreqError::UnexpectedType {
                offset,
                expected: Kind::String,
                found: other.kind(),
            }),
        }
    }

    fn read_string_body(&mut self, offset: u64, length: u32) -> Result<String, WordfreqError> {
        let length = match usize::try_from(length) {
            Ok(length) if length <= MAX_STRING_BYTES => length,
            _ => {
                return Err(WordfreqError::StringTooLong {
                    offset,
                    length: u64::from(length),
                });
            }
        };
        let mut bytes = vec![0; length];
        self.read_bytes(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_| WordfreqError::NotUtf8 { offset })
    }

    fn read_head(&mut self) -> Result<Head, WordfreqError> {
        let offset = self.offset;
        let marker = self.read_u8()?;
        let head = match marker {
            0x00..=0x7f => Head::Integer(u64::from(marker)),
            0x80..=0x8f => Head::Map(u32::from(marker & 0x0f)),
            0x90..=0x9f => Head::Array(u32::from(marker & 0x0f)),
            0xa0..=0xbf => Head::String(u32::from(marker & 0x1f)),
            0xcc => Head::Integer(u64::from(self.read_u8()?)),
            0xcd => Head::Integer(u64::from(self.read_u16()?)),
            0xce => Head::Integer(u64::from(self.read_u32()?)),
            0xd9 => Head::String(u32::from(self.read_u8()?)),
            0xda => Head::String(u32::from(self.read_u16()?)),
            0xdb => Head::String(self.read_u32()?),
            0xdc => Head::Array(u32::from(self.read_u16()?)),
            0xdd => Head::Array(self.read_u32()?),
            0xde => Head::Map(u32::from(self.read_u16()?)),
            0xdf => Head::Map(self.read_u32()?),
            _ => return Err(WordfreqError::UnknownType { offset, marker }),
        };
        Ok(head)
    }

    fn read_bytes(&mut self, buffer: &mut [u8]) -> Result<(), WordfreqError> {
        self.stream.read_exact(buffer)?;
        self.offset += buffer.len() as u64;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, WordfreqError> {
        let mut bytes = [0; 1];
        self.read_bytes(&mut bytes)?;
        Ok(bytes[0])
    }

    fn read_u16(&mut self) -> Result<u16, WordfreqError> {
        let mut bytes = [0; 2];
        self.read_bytes(&mut bytes)?;
        Ok(u16::from_be_bytes(bytes))
    }

    fn read_u32(&mut self) -> Result<u32, WordfreqError> {
        let mut bytes = [0; 4];
        self.read_bytes(&mut bytes)?;
        Ok(u32::from_be_bytes(bytes))
    }
}
