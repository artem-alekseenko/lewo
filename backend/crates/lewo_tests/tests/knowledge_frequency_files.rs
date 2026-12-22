//! Frequency source readers of feature 020 (T019, T020, contracts/README.md,
//! research.md R4 and R5, FM-001).
//!
//! Files are built in the test: gzip over a MessagePack array of the header map
//! and the frequency lists, and gzip over a ustar archive of WordNet members.
//! Bad records stop the read with a named error.

use std::io::{Cursor, Write as _};

use flate2::Compression;
use flate2::write::GzEncoder;
use knowledge::infrastructure::frequency_files::{
    Kind, MAX_MEMBER_BYTES, MAX_STRING_BYTES, WordfreqError, WordfreqForm, WordfreqReader,
    WordnetError, WordnetPos, WordnetSense, read_wordnet,
};
use sha2::{Digest as _, Sha256};

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).expect("write gzip");
    encoder.finish().expect("finish gzip")
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn array(length: u16, out: &mut Vec<u8>) {
    if length < 16 {
        out.push(0x90 | length as u8);
    } else {
        out.push(0xdc);
        out.extend_from_slice(&length.to_be_bytes());
    }
}

fn string(bytes: &[u8], out: &mut Vec<u8>) {
    if bytes.len() < 32 {
        out.push(0xa0 | bytes.len() as u8);
    } else if let Ok(length) = u8::try_from(bytes.len()) {
        out.extend_from_slice(&[0xd9, length]);
    } else {
        out.push(0xdb);
        out.extend_from_slice(&u32::try_from(bytes.len()).expect("length").to_be_bytes());
    }
    out.extend_from_slice(bytes);
}

fn header(out: &mut Vec<u8>) {
    out.push(0x82);
    string(b"format", out);
    string(b"cB", out);
    string(b"version", out);
    out.push(0x01);
}

/// A `cB` file: the header, then list `i` holding the forms of `-i` centibels.
fn cb_file(lists: &[&[&[u8]]]) -> Vec<u8> {
    let mut out = Vec::new();
    array(
        u16::try_from(lists.len() + 1).expect("list count"),
        &mut out,
    );
    header(&mut out);
    for list in lists {
        array(u16::try_from(list.len()).expect("list length"), &mut out);
        for form in *list {
            string(form, &mut out);
        }
    }
    out
}

fn read_all(compressed: &[u8]) -> Result<(Vec<(String, String)>, String), WordfreqError> {
    let mut reader = WordfreqReader::new(compressed)?;
    let mut forms = Vec::new();
    while let Some(WordfreqForm { form, zipf }) = reader.next_form()? {
        forms.push((form, zipf.to_string()));
    }
    Ok((forms, reader.finish()?))
}

#[test]
fn reads_forms_with_zipf_values_and_the_file_digest() {
    let mut lists: Vec<&[&[u8]]> = vec![&[b"the", b"of"], &[], &[b"dog"]];
    // List 799 is the last one of Wordfreq 3.1.1: Zipf 1.01.
    let rarest: &[&[u8]] = &["café".as_bytes()];
    lists.resize(800, &[]);
    lists[799] = rarest;
    let compressed = gzip(&cb_file(&lists));

    let (forms, digest) = read_all(&compressed).expect("valid file");

    let expected = [
        ("the", "9.00"),
        ("of", "9.00"),
        ("dog", "8.98"),
        ("café", "1.01"),
    ];
    let forms: Vec<(&str, &str)> = forms
        .iter()
        .map(|(form, zipf)| (form.as_str(), zipf.as_str()))
        .collect();
    assert_eq!(forms, expected);
    assert_eq!(digest, sha256_hex(&compressed));
}

#[test]
fn finish_checks_unread_forms_before_giving_the_digest() {
    let compressed = gzip(&cb_file(&[&[b"the"], &[b"dog"]]));
    let reader = WordfreqReader::new(compressed.as_slice()).expect("header");
    assert_eq!(reader.finish().expect("digest"), sha256_hex(&compressed));

    let mut bad = cb_file(&[&[b"the"]]);
    *bad.last_mut().expect("byte") = 0xff;
    let reader = WordfreqReader::new(Cursor::new(gzip(&bad))).expect("header");
    assert!(matches!(
        reader.finish(),
        Err(WordfreqError::NotUtf8 { .. })
    ));
}

#[test]
fn a_wrong_header_is_a_named_error() {
    let mut wrong_format = Vec::new();
    array(1, &mut wrong_format);
    wrong_format.push(0x82);
    string(b"format", &mut wrong_format);
    string(b"cX", &mut wrong_format);
    string(b"version", &mut wrong_format);
    wrong_format.push(0x01);

    let mut wrong_version = Vec::new();
    array(1, &mut wrong_version);
    wrong_version.push(0x82);
    string(b"format", &mut wrong_version);
    string(b"cB", &mut wrong_version);
    string(b"version", &mut wrong_version);
    wrong_version.push(0x02);

    let mut not_an_array = Vec::new();
    header(&mut not_an_array);

    for bytes in [wrong_format, wrong_version, not_an_array] {
        let result = WordfreqReader::new(Cursor::new(gzip(&bytes)));
        assert!(
            matches!(result, Err(WordfreqError::BadHeader)),
            "bytes {bytes:02x?}"
        );
    }
}

#[test]
fn an_unknown_type_is_a_named_error() {
    let mut bytes = cb_file(&[]);
    // Rewrite the top-level array to hold one list, then put a float there.
    bytes[0] = 0x92;
    bytes.extend_from_slice(&[0xcb, 0, 0, 0, 0, 0, 0, 0, 0]);
    let header_length = cb_file(&[]).len() as u64;
    let mut reader = WordfreqReader::new(Cursor::new(gzip(&bytes))).expect("header");
    match reader.next_form() {
        Err(WordfreqError::UnknownType { offset, marker }) => {
            assert_eq!(marker, 0xcb);
            assert_eq!(offset, header_length);
        }
        other => panic!("expected UnknownType, got {other:?}"),
    }
}

#[test]
fn a_known_type_in_the_wrong_place_is_a_named_error() {
    let mut bytes = cb_file(&[]);
    bytes[0] = 0x92;
    array(1, &mut bytes);
    bytes.push(0x05);
    let mut reader = WordfreqReader::new(Cursor::new(gzip(&bytes))).expect("header");
    assert!(matches!(
        reader.next_form(),
        Err(WordfreqError::UnexpectedType {
            expected: Kind::String,
            found: Kind::Integer,
            ..
        })
    ));
}

#[test]
fn a_long_string_is_a_named_error() {
    let longest = vec![b'a'; MAX_STRING_BYTES];
    let too_long = vec![b'a'; MAX_STRING_BYTES + 1];
    let compressed = gzip(&cb_file(&[&[&longest, &too_long]]));
    let mut reader = WordfreqReader::new(compressed.as_slice()).expect("header");

    let first = reader
        .next_form()
        .expect("64 KiB is accepted")
        .expect("form");
    assert_eq!(first.form.len(), MAX_STRING_BYTES);
    match reader.next_form() {
        Err(WordfreqError::StringTooLong { length, .. }) => {
            assert_eq!(length, (MAX_STRING_BYTES + 1) as u64);
        }
        other => panic!("expected StringTooLong, got {other:?}"),
    }
}

#[test]
fn invalid_utf8_is_a_named_error() {
    let compressed = gzip(&cb_file(&[&[b"ok", b"\xc3\x28"]]));
    let mut reader = WordfreqReader::new(compressed.as_slice()).expect("header");
    assert!(reader.next_form().expect("first form").is_some());
    assert!(matches!(
        reader.next_form(),
        Err(WordfreqError::NotUtf8 { .. })
    ));
}

#[test]
fn truncated_and_trailing_data_are_named_errors() {
    let mut truncated = cb_file(&[&[b"dog"]]);
    truncated.pop();
    let mut reader = WordfreqReader::new(Cursor::new(gzip(&truncated))).expect("header");
    assert!(matches!(reader.next_form(), Err(WordfreqError::Truncated)));

    let mut trailing = cb_file(&[&[b"dog"]]);
    trailing.push(0xa0);
    let reader = WordfreqReader::new(Cursor::new(gzip(&trailing))).expect("header");
    assert!(matches!(reader.finish(), Err(WordfreqError::TrailingData)));
}

#[test]
fn more_lists_than_zipf_values_is_a_named_error() {
    let lists: Vec<&[&[u8]]> = vec![&[]; 901];
    let result = WordfreqReader::new(Cursor::new(gzip(&cb_file(&lists))));
    assert!(matches!(
        result,
        Err(WordfreqError::TooManyLists { lists: 901 })
    ));
}

const TAR_BLOCK: usize = 512;

fn set_checksum(header: &mut [u8; TAR_BLOCK]) {
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

/// A POSIX ustar header for a member of `size` bytes.
fn tar_header(name: &str, size: u64, typeflag: u8) -> [u8; TAR_BLOCK] {
    let mut header = [0; TAR_BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = typeflag;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    set_checksum(&mut header);
    header
}

fn tar_member(name: &str, body: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&tar_header(name, body.len() as u64, b'0'));
    out.extend_from_slice(body);
    out.resize(out.len().next_multiple_of(TAR_BLOCK), 0);
}

fn tar(members: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tar_header("dict/", 0, b'5'));
    for (name, body) in members {
        tar_member(name, body.as_bytes(), &mut out);
    }
    out.resize(out.len() + 2 * TAR_BLOCK, 0);
    out
}

const INDEX_SENSE: &str = "\
dog%1:05:00:: 02084071 1 42
dog%2:38:00:: 02005948 1 3
ice_cream%1:13:00:: 07614500 1 0
quick%5:00:00:fast:01 00977175 1 2
quickly%4:02:00:: 00085811 1 9
";
const DATA_NOUN: &str = concat!(
    "  1 This software and database is being provided to you, the LICENSEE, by\n",
    "02084071 05 n 03 dog 0 domestic_dog 0 Canis_familiaris 0 001 @ 02083346 n 0000 ",
    "| a member of the genus Canis; \"the dog barked all night\"  \n",
    "07614500 13 n 01 ice_cream 0 000 | frozen dessert  \n",
);
const DATA_VERB: &str =
    "02005948 38 v 01 dog 0 000 01 + 08 00 | go after with the intent to catch  \n";
const DATA_ADJ: &str = "00977175 00 s 01 quick 0 000 | moving quickly  \n";
const DATA_ADV: &str = "00085811 02 r 01 quickly 0 000 | with rapid movements  \n";

fn wordnet_members() -> Vec<(&'static str, &'static str)> {
    vec![
        ("dict/data.noun", DATA_NOUN),
        ("dict/index.noun", "skipped member\n"),
        ("dict/data.verb", DATA_VERB),
        ("dict/data.adj", DATA_ADJ),
        ("dict/data.adv", DATA_ADV),
        ("dict/index.sense", INDEX_SENSE),
    ]
}

fn sense(
    sense_key: &str,
    word: &str,
    pos: WordnetPos,
    gloss: &str,
    tag_count: Option<u32>,
) -> WordnetSense {
    WordnetSense {
        sense_key: sense_key.to_owned(),
        word: word.to_owned(),
        pos,
        gloss: gloss.to_owned(),
        tag_count,
    }
}

#[test]
fn reads_wordnet_senses_with_glosses_counts_and_the_file_digest() {
    let compressed = gzip(&tar(&wordnet_members()));

    let file = read_wordnet(compressed.as_slice()).expect("valid archive");

    let expected = vec![
        sense(
            "dog%1:05:00::",
            "dog",
            WordnetPos::Noun,
            "a member of the genus Canis; \"the dog barked all night\"",
            Some(42),
        ),
        sense(
            "dog%2:38:00::",
            "dog",
            WordnetPos::Verb,
            "go after with the intent to catch",
            Some(3),
        ),
        sense(
            "ice_cream%1:13:00::",
            "ice cream",
            WordnetPos::Noun,
            "frozen dessert",
            None,
        ),
        sense(
            "quick%5:00:00:fast:01",
            "quick",
            WordnetPos::AdjectiveSatellite,
            "moving quickly",
            Some(2),
        ),
        sense(
            "quickly%4:02:00::",
            "quickly",
            WordnetPos::Adverb,
            "with rapid movements",
            Some(9),
        ),
    ];
    assert_eq!(file.senses, expected);
    assert_eq!(file.digest, sha256_hex(&compressed));
    assert_eq!(file.senses[3].pos.code(), 's');
}

#[test]
fn a_missing_member_is_a_named_error() {
    let mut members = wordnet_members();
    members.retain(|(name, _)| *name != "dict/data.adv");
    let result = read_wordnet(Cursor::new(gzip(&tar(&members))));
    assert!(matches!(
        result,
        Err(WordnetError::MissingMember {
            name: "dict/data.adv"
        })
    ));
}

#[test]
fn a_bad_checksum_is_a_named_error() {
    let mut archive = tar(&wordnet_members());
    // The `dict/index.noun` header follows the directory entry and the noun file.
    let offset = TAR_BLOCK + TAR_BLOCK + DATA_NOUN.len().next_multiple_of(TAR_BLOCK);
    assert_eq!(&archive[offset..offset + 15], b"dict/index.noun");
    archive[offset + 5] = b'X';
    match read_wordnet(Cursor::new(gzip(&archive))) {
        Err(WordnetError::BadChecksum { offset: found }) => {
            assert_eq!(found, offset as u64);
        }
        other => panic!("expected BadChecksum, got {other:?}"),
    }
}

#[test]
fn an_oversized_member_is_a_named_error() {
    let mut archive = Vec::new();
    archive.extend_from_slice(&tar_header("dict/data.noun", MAX_MEMBER_BYTES + 1, b'0'));
    archive.resize(archive.len() + 2 * TAR_BLOCK, 0);
    match read_wordnet(Cursor::new(gzip(&archive))) {
        Err(WordnetError::MemberTooLarge { name, size }) => {
            assert_eq!(name, "dict/data.noun");
            assert_eq!(size, MAX_MEMBER_BYTES + 1);
        }
        other => panic!("expected MemberTooLarge, got {other:?}"),
    }
}

#[test]
fn a_bad_line_is_a_named_error() {
    let short_index = "dog%1:05:00:: 02084071 1 42\ndog%2:38:00:: 02005948 1\n";
    let short_key = "dog%1: 02084071 1 42\n";
    let satellite_without_head = "quick%5:00:00:: 00977175 1 2\n";
    let head_without_satellite = "dog%1:05:00:fast:01 02084071 1 42\n";
    let no_gloss = "02005948 38 v 01 dog 0 000 01 + 08 00\n";
    let wrong_type = "02005948 38 n 01 dog 0 000 01 + 08 00 | go after\n";
    let no_words = "02084071 05 n | definition\n";
    let short_pointer = "02084071 05 n 01 dog 0 001 @ 02083346 n | definition\n";
    let no_frames = "02005948 38 v 01 dog 0 000 | go after\n";
    let extra_field = "00085811 02 r 01 quickly 0 000 extra | with rapid movements\n";
    let cases = [
        ("dict/index.sense", short_index, "dict/index.sense", 2),
        ("dict/index.sense", short_key, "dict/index.sense", 1),
        (
            "dict/index.sense",
            satellite_without_head,
            "dict/index.sense",
            1,
        ),
        (
            "dict/index.sense",
            head_without_satellite,
            "dict/index.sense",
            1,
        ),
        ("dict/data.verb", no_gloss, "dict/data.verb", 1),
        ("dict/data.verb", wrong_type, "dict/data.verb", 1),
        ("dict/data.noun", no_words, "dict/data.noun", 1),
        ("dict/data.noun", short_pointer, "dict/data.noun", 1),
        ("dict/data.verb", no_frames, "dict/data.verb", 1),
        ("dict/data.adv", extra_field, "dict/data.adv", 1),
    ];
    for (replaced, body, expected_member, expected_line) in cases {
        let mut members = wordnet_members();
        for member in &mut members {
            if member.0 == replaced {
                member.1 = body;
            }
        }
        match read_wordnet(Cursor::new(gzip(&tar(&members)))) {
            Err(WordnetError::BadLine { member, line }) => {
                assert_eq!((member, line), (expected_member, expected_line));
            }
            other => panic!("expected BadLine for {body:?}, got {other:?}"),
        }
    }
}

#[test]
fn a_long_line_a_missing_synset_and_truncation_are_named_errors() {
    let long_line = format!("{}\n", "a".repeat(MAX_STRING_BYTES + 1));
    let mut members = wordnet_members();
    members[2].1 = &long_line;
    assert!(matches!(
        read_wordnet(Cursor::new(gzip(&tar(&members)))),
        Err(WordnetError::LineTooLong {
            member: "dict/data.verb",
            line: 1
        })
    ));

    let mut members = wordnet_members();
    members[4].1 = "";
    match read_wordnet(Cursor::new(gzip(&tar(&members)))) {
        Err(WordnetError::MissingSynset { sense_key }) => {
            assert_eq!(sense_key, "quickly%4:02:00::");
        }
        other => panic!("expected MissingSynset, got {other:?}"),
    }

    let mut archive = tar(&wordnet_members());
    archive.truncate(archive.len() - 3 * TAR_BLOCK);
    assert!(matches!(
        read_wordnet(Cursor::new(gzip(&archive))),
        Err(WordnetError::Truncated)
    ));
}
