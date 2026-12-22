//! Wordfreq `cB` reader of feature 020 (T019, contracts/README.md, research.md R4, FM-001).
//!
//! Files are built in the test: gzip over a MessagePack array of the header map
//! and the frequency lists. Bad records stop the read with a named error.

use std::io::{Cursor, Write as _};

use flate2::Compression;
use flate2::write::GzEncoder;
use knowledge::infrastructure::frequency_files::{
    Kind, MAX_STRING_BYTES, WordfreqError, WordfreqForm, WordfreqReader,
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
