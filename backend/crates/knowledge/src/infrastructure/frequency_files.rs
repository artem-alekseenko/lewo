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
//!
//! [`read_wordnet`] reads `WNdb-3.0.tar.gz` of WordNet 3.0: gzip, then a ustar
//! archive whose members `dict/index.sense` and `dict/data.{noun,verb,adj,adv}`
//! are joined on part of speech and synset offset. Other members are skipped.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read};

use flate2::read::MultiGzDecoder;
use sha2::{Digest as _, Sha256};

use crate::application::import_frequency::{FrequencyFile, FrequencyFileError, FrequencyRecord};
use crate::application::import_snapshot::SnapshotDigest;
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

/// Largest accepted tar member: 64 MiB (contracts/README.md limits).
pub const MAX_MEMBER_BYTES: u64 = 64 * 1024 * 1024;

/// The archive member holding sense keys, synset offsets and counts.
pub const WORDNET_INDEX: &str = "dict/index.sense";

/// The archive members holding synsets and glosses, by [`WordnetPos::data_member`].
pub const WORDNET_DATA: [&str; 4] = [
    "dict/data.noun",
    "dict/data.verb",
    "dict/data.adj",
    "dict/data.adv",
];

const BLOCK: usize = 512;

/// A WordNet part of speech, from the `ss_type` digit of a sense key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordnetPos {
    Noun,
    Verb,
    Adjective,
    AdjectiveSatellite,
    Adverb,
}

impl WordnetPos {
    /// The WordNet letter: `n`, `v`, `a`, `s` or `r`.
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Noun => 'n',
            Self::Verb => 'v',
            Self::Adjective => 'a',
            Self::AdjectiveSatellite => 's',
            Self::Adverb => 'r',
        }
    }

    /// The index in [`WORDNET_DATA`] of the data file holding this part of speech.
    #[must_use]
    pub const fn data_member(self) -> usize {
        match self {
            Self::Noun => 0,
            Self::Verb => 1,
            Self::Adjective | Self::AdjectiveSatellite => 2,
            Self::Adverb => 3,
        }
    }

    const fn from_sense_type(digit: u8) -> Option<Self> {
        match digit {
            b'1' => Some(Self::Noun),
            b'2' => Some(Self::Verb),
            b'3' => Some(Self::Adjective),
            b'4' => Some(Self::Adverb),
            b'5' => Some(Self::AdjectiveSatellite),
            _ => None,
        }
    }
}

/// One WordNet sense with its gloss and SemCor count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordnetSense {
    /// The sense key as written in `index.sense`, e.g. `dog%1:05:00::`.
    pub sense_key: String,
    /// The lemma of the sense key, with `_` replaced by a space.
    pub word: String,
    pub pos: WordnetPos,
    /// The synset gloss: the text after ` | ` of the data line, without trailing spaces.
    pub gloss: String,
    /// The `tag_cnt` of `index.sense`; `None` where it is 0.
    pub tag_count: Option<u32>,
}

/// All senses of `index.sense`, in file order, and the lowercase hex SHA-256 of
/// the compressed archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordnetFile {
    pub senses: Vec<WordnetSense>,
    pub digest: String,
}

/// Reading the WordNet archive failed. `offset` is the byte offset of a tar
/// header in the decompressed stream; `line` counts from 1 within the member.
#[derive(Debug)]
pub enum WordnetError {
    Io(io::Error),
    /// The stream ended inside a tar header or member, or before the end block.
    Truncated,
    /// The stored header checksum differs from the sum of the header bytes.
    BadChecksum {
        offset: u64,
    },
    /// A header that is not ustar or has an unreadable size.
    BadHeader {
        offset: u64,
    },
    /// A member larger than [`MAX_MEMBER_BYTES`].
    MemberTooLarge {
        name: String,
        size: u64,
    },
    /// A required member appears twice.
    DuplicateMember {
        name: &'static str,
    },
    /// A required member is absent.
    MissingMember {
        name: &'static str,
    },
    /// A line longer than [`MAX_STRING_BYTES`].
    LineTooLong {
        member: &'static str,
        line: u64,
    },
    /// A line that does not have the WordNet format of its member.
    BadLine {
        member: &'static str,
        line: u64,
    },
    /// A sense whose synset offset is absent from its data file.
    MissingSynset {
        sense_key: String,
    },
}

impl fmt::Display for WordnetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "wordnet read failed: {error}"),
            Self::Truncated => f.write_str("wordnet archive is truncated"),
            Self::BadChecksum { offset } => {
                write!(f, "wordnet tar header at byte {offset}: bad checksum")
            }
            Self::BadHeader { offset } => {
                write!(f, "wordnet tar header at byte {offset}: not a ustar header")
            }
            Self::MemberTooLarge { name, size } => write!(
                f,
                "wordnet member {name} has {size} bytes, at most {MAX_MEMBER_BYTES}"
            ),
            Self::DuplicateMember { name } => write!(f, "wordnet member {name} appears twice"),
            Self::MissingMember { name } => write!(f, "wordnet member {name} is missing"),
            Self::LineTooLong { member, line } => write!(
                f,
                "wordnet {member} line {line} exceeds {MAX_STRING_BYTES} bytes"
            ),
            Self::BadLine { member, line } => {
                write!(f, "wordnet {member} line {line} is malformed")
            }
            Self::MissingSynset { sense_key } => {
                write!(
                    f,
                    "wordnet sense {sense_key} has no synset in its data file"
                )
            }
        }
    }
}

impl std::error::Error for WordnetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for WordnetError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(error)
        }
    }
}

/// One `index.sense` line before the join with its data file.
struct IndexEntry {
    sense_key: String,
    word: String,
    pos: WordnetPos,
    offset: u32,
    tag_count: Option<u32>,
}

/// A parsed tar header.
struct Member {
    name: Vec<u8>,
    size: u64,
    regular: bool,
}

/// Reads the gzip ustar WordNet archive, joins `index.sense` with the data files
/// and returns the senses with the digest of the compressed bytes.
pub fn read_wordnet<R: Read>(compressed: R) -> Result<WordnetFile, WordnetError> {
    let hashing = HashingReader {
        inner: compressed,
        hasher: Sha256::new(),
    };
    let mut stream = BufReader::new(MultiGzDecoder::new(hashing));
    let mut index: Option<Vec<IndexEntry>> = None;
    let mut glosses: [Option<HashMap<u32, String>>; 4] = Default::default();
    let mut offset = 0_u64;
    loop {
        let mut header = [0_u8; BLOCK];
        stream.read_exact(&mut header)?;
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        let member = parse_tar_header(&header, offset)?;
        if member.size > MAX_MEMBER_BYTES {
            return Err(WordnetError::MemberTooLarge {
                name: String::from_utf8_lossy(&member.name).into_owned(),
                size: member.size,
            });
        }
        let mut body = (&mut stream).take(member.size);
        if member.regular && member.name == WORDNET_INDEX.as_bytes() {
            if index.is_some() {
                return Err(WordnetError::DuplicateMember {
                    name: WORDNET_INDEX,
                });
            }
            let mut entries = Vec::new();
            read_lines(&mut body, WORDNET_INDEX, |line| {
                entries.push(parse_index_line(line)?);
                Some(())
            })?;
            index = Some(entries);
        } else if let Some(slot) = WORDNET_DATA
            .iter()
            .position(|name| member.regular && member.name == name.as_bytes())
        {
            let name = WORDNET_DATA[slot];
            if glosses[slot].is_some() {
                return Err(WordnetError::DuplicateMember { name });
            }
            let mut synsets = HashMap::new();
            read_lines(&mut body, name, |line| {
                // Lines of the licence header start with two spaces.
                if line.starts_with("  ") {
                    return Some(());
                }
                let (synset, gloss) = parse_data_line(line, slot)?;
                synsets.insert(synset, gloss).is_none().then_some(())
            })?;
            glosses[slot] = Some(synsets);
        }
        skip_exact(&mut body)?;
        let padding = member.size.next_multiple_of(BLOCK as u64) - member.size;
        skip_exact(&mut (&mut stream).take(padding))?;
        offset += BLOCK as u64 + member.size + padding;
    }
    io::copy(&mut stream, &mut io::sink())?;
    let mut decoder = stream.into_inner();
    io::copy(decoder.get_mut(), &mut io::sink())?;
    let digest = decoder.into_inner().hasher.finalize();

    let index = index.ok_or(WordnetError::MissingMember {
        name: WORDNET_INDEX,
    })?;
    let mut data = Vec::with_capacity(WORDNET_DATA.len());
    for (slot, synsets) in glosses.into_iter().enumerate() {
        data.push(synsets.ok_or(WordnetError::MissingMember {
            name: WORDNET_DATA[slot],
        })?);
    }
    let senses = index
        .into_iter()
        .map(|entry| {
            let Some(gloss) = data[entry.pos.data_member()].get(&entry.offset) else {
                return Err(WordnetError::MissingSynset {
                    sense_key: entry.sense_key,
                });
            };
            Ok(WordnetSense {
                gloss: gloss.clone(),
                sense_key: entry.sense_key,
                word: entry.word,
                pos: entry.pos,
                tag_count: entry.tag_count,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(WordnetFile {
        senses,
        digest: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
    })
}

/// Consumes the rest of a limited reader; ending early means the archive is truncated.
fn skip_exact<R: Read>(limited: &mut io::Take<R>) -> Result<(), WordnetError> {
    io::copy(limited, &mut io::sink())?;
    if limited.limit() == 0 {
        Ok(())
    } else {
        Err(WordnetError::Truncated)
    }
}

/// Checks the checksum and the ustar magic and reads name, size and type.
fn parse_tar_header(header: &[u8; BLOCK], offset: u64) -> Result<Member, WordnetError> {
    let stored = octal(&header[148..156]).ok_or(WordnetError::BadChecksum { offset })?;
    let computed: u64 = header
        .iter()
        .enumerate()
        .map(|(position, byte)| {
            if (148..156).contains(&position) {
                u64::from(b' ')
            } else {
                u64::from(*byte)
            }
        })
        .sum();
    if stored != computed {
        return Err(WordnetError::BadChecksum { offset });
    }
    if &header[257..262] != b"ustar" {
        return Err(WordnetError::BadHeader { offset });
    }
    let size = octal(&header[124..136]).ok_or(WordnetError::BadHeader { offset })?;
    let mut name = until_nul(&header[0..100]).to_vec();
    // POSIX ustar (`ustar\0`) keeps a path prefix; the GNU header uses those bytes otherwise.
    let prefix = until_nul(&header[345..500]);
    if header[262] == 0 && !prefix.is_empty() {
        name = [prefix, b"/", &name].concat();
    }
    Ok(Member {
        name,
        size,
        regular: matches!(header[156], b'0' | 0),
    })
}

fn until_nul(field: &[u8]) -> &[u8] {
    field.split(|byte| *byte == 0).next().unwrap_or(field)
}

fn octal(field: &[u8]) -> Option<u64> {
    let digits = until_nul(field).trim_ascii();
    if digits.is_empty() || !digits.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
        return None;
    }
    u64::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok()
}

/// Calls `each` for every line of `body`; `None` from `each` is a bad line.
fn read_lines(
    body: &mut impl BufRead,
    member: &'static str,
    mut each: impl FnMut(&str) -> Option<()>,
) -> Result<(), WordnetError> {
    let mut buffer = Vec::new();
    let mut line = 0_u64;
    loop {
        buffer.clear();
        let read = body
            .by_ref()
            .take(MAX_STRING_BYTES as u64 + 1)
            .read_until(b'\n', &mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        line += 1;
        if buffer.last() == Some(&b'\n') {
            buffer.pop();
        } else if buffer.len() > MAX_STRING_BYTES {
            return Err(WordnetError::LineTooLong { member, line });
        }
        std::str::from_utf8(&buffer)
            .ok()
            .and_then(&mut each)
            .ok_or(WordnetError::BadLine { member, line })?;
    }
}

/// `sense_key synset_offset sense_number tag_cnt`.
fn parse_index_line(line: &str) -> Option<IndexEntry> {
    let mut fields = line.split(' ');
    let sense_key = fields.next()?;
    let offset = synset_offset(fields.next()?)?;
    decimal(fields.next()?)?;
    let tag_count = decimal(fields.next()?)?;
    if fields.next().is_some() {
        return None;
    }
    let (lemma, ss_type) = parse_sense_key(sense_key)?;
    Some(IndexEntry {
        sense_key: sense_key.to_owned(),
        word: lemma.replace('_', " "),
        pos: WordnetPos::from_sense_type(ss_type)?,
        offset,
        tag_count: (tag_count > 0).then_some(tag_count),
    })
}

/// `lemma%ss_type:lex_filenum:lex_id:head_word:head_id`; gives the lemma and
/// `ss_type`. Only a satellite (`5`) has a head word and head id.
fn parse_sense_key(sense_key: &str) -> Option<(&str, u8)> {
    let (lemma, lexical) = sense_key.split_once('%')?;
    let mut parts = lexical.split(':');
    let ss_type = parts.next()?;
    let lex_filenum = parts.next()?;
    let lex_id = parts.next()?;
    let head_word = parts.next()?;
    let head_id = parts.next()?;
    let &[ss_type] = ss_type.as_bytes() else {
        return None;
    };
    let head_valid = if ss_type == b'5' {
        !head_word.is_empty() && fixed(head_id, 2, 10)
    } else {
        head_word.is_empty() && head_id.is_empty()
    };
    let valid = !lemma.is_empty()
        && parts.next().is_none()
        && fixed(lex_filenum, 2, 10)
        && fixed(lex_id, 2, 10)
        && head_valid;
    valid.then_some((lemma, ss_type))
}

/// `synset_offset lex_filenum ss_type w_cnt word lex_id [word lex_id...] p_cnt
/// [ptr...] [frames...] | gloss`, in the data file `slot`. A pointer is
/// `pointer_symbol synset_offset pos source/target`; only `data.verb` has frames,
/// `f_cnt` followed by `+ f_num w_num` each.
fn parse_data_line(line: &str, slot: usize) -> Option<(u32, String)> {
    let (synset, gloss) = line.split_once(" | ")?;
    let mut fields = synset.split(' ');
    let offset = synset_offset(fields.next()?)?;
    let lex_filenum = fields.next()?;
    let ss_type = fields.next()?;
    let expected: &[&str] = match slot {
        0 => &["n"],
        1 => &["v"],
        2 => &["a", "s"],
        _ => &["r"],
    };
    if !fixed(lex_filenum, 2, 10) || !expected.contains(&ss_type) {
        return None;
    }
    let words = count(fields.next()?, 2, 16)?;
    if words == 0 {
        return None;
    }
    for _ in 0..words {
        let word = fields.next()?;
        if word.is_empty() || !fixed(fields.next()?, 1, 16) {
            return None;
        }
    }
    for _ in 0..count(fields.next()?, 3, 10)? {
        let symbol = fields.next()?;
        let target = fields.next()?;
        let pos = fields.next()?;
        let valid = !symbol.is_empty()
            && synset_offset(target).is_some()
            && ["n", "v", "a", "s", "r"].contains(&pos)
            && fixed(fields.next()?, 4, 16);
        if !valid {
            return None;
        }
    }
    if slot == 1 {
        for _ in 0..count(fields.next()?, 2, 10)? {
            let valid = fields.next()? == "+"
                && fixed(fields.next()?, 2, 10)
                && fixed(fields.next()?, 2, 16);
            if !valid {
                return None;
            }
        }
    }
    if fields.next().is_some() {
        return None;
    }
    Some((offset, gloss.trim_end_matches(' ').to_owned()))
}

/// Whether `field` has exactly `length` digits of `radix`.
fn fixed(field: &str, length: usize, radix: u32) -> bool {
    field.len() == length && field.chars().all(|digit| digit.is_digit(radix))
}

/// A count field of exactly `length` digits of `radix`.
fn count(field: &str, length: usize, radix: u32) -> Option<u32> {
    if fixed(field, length, radix) {
        u32::from_str_radix(field, radix).ok()
    } else {
        None
    }
}

fn synset_offset(field: &str) -> Option<u32> {
    if field.len() == 8 {
        decimal(field)
    } else {
        None
    }
}

fn decimal(field: &str) -> Option<u32> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// A finished file digest as the digest type of the frequency import.
fn file_digest(hex: &str) -> Result<SnapshotDigest, FrequencyFileError> {
    SnapshotDigest::parse_hex(hex).map_err(|_| FrequencyFileError("bad file digest".to_owned()))
}

/// Wordfreq forms as records of the frequency import (FR-010).
impl<R: Read> FrequencyFile for WordfreqReader<R> {
    fn next_record(&mut self) -> Result<Option<FrequencyRecord>, FrequencyFileError> {
        let form = self
            .next_form()
            .map_err(|error| FrequencyFileError(error.to_string()))?;
        Ok(form.map(|WordfreqForm { form, zipf }| FrequencyRecord::Form { form, zipf }))
    }

    fn finish(self) -> Result<SnapshotDigest, FrequencyFileError> {
        let hex = Self::finish(self).map_err(|error| FrequencyFileError(error.to_string()))?;
        file_digest(&hex)
    }
}

/// The senses of a read WordNet archive as records of the frequency import (FR-010).
pub struct WordnetRecords {
    senses: std::vec::IntoIter<WordnetSense>,
    digest: String,
}

impl From<WordnetFile> for WordnetRecords {
    fn from(file: WordnetFile) -> Self {
        Self {
            senses: file.senses.into_iter(),
            digest: file.digest,
        }
    }
}

impl FrequencyFile for WordnetRecords {
    fn next_record(&mut self) -> Result<Option<FrequencyRecord>, FrequencyFileError> {
        Ok(self.senses.next().map(|sense| FrequencyRecord::Sense {
            sense_key: sense.sense_key,
            word: sense.word,
            pos: sense.pos.code().to_string(),
            gloss: sense.gloss,
            tag_count: sense.tag_count,
        }))
    }

    fn finish(self) -> Result<SnapshotDigest, FrequencyFileError> {
        file_digest(&self.digest)
    }
}
