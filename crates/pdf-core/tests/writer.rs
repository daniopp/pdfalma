//! Test del writer: fixture costruite in codice, nessun asset.

use pdf_core::{Document, Limits, Object, Reference};

/// Costruttore di PDF minimi con offset xref calcolati mentre si scrive.
struct Builder {
    buffer: Vec<u8>,
    entries: Vec<(u32, u16, usize)>,
}

impl Builder {
    fn new() -> Self {
        Self {
            buffer: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            entries: Vec::new(),
        }
    }

    fn object(&mut self, number: u32, generation: u16, body: &[u8]) -> &mut Self {
        let offset = self.buffer.len();
        self.entries.push((number, generation, offset));
        self.buffer
            .extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
        self.buffer.extend_from_slice(body);
        self.buffer.extend_from_slice(b"\nendobj\n");
        self
    }

    fn stream(&mut self, number: u32, dict_tail: &str, raw: &[u8]) -> &mut Self {
        let mut body = format!("<< /Length {}{dict_tail} >>\nstream\n", raw.len()).into_bytes();
        body.extend_from_slice(raw);
        body.extend_from_slice(b"\nendstream");
        self.object(number, 0, &body)
    }

    fn finish(self, trailer: &str) -> (Vec<u8>, usize) {
        let mut buffer = self.buffer;
        let mut entries = self.entries;
        entries.sort_by_key(|(number, _, _)| *number);

        let xref_offset = buffer.len();
        buffer.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \n");

        let mut index = 0;
        while index < entries.len() {
            let first = entries[index].0;
            let mut last = index;
            while last + 1 < entries.len() && entries[last + 1].0 == entries[last].0 + 1 {
                last += 1;
            }
            buffer.extend_from_slice(format!("{first} {}\n", last - index + 1).as_bytes());
            for (_, generation, offset) in &entries[index..=last] {
                buffer.extend_from_slice(format!("{offset:010} {generation:05} n \n").as_bytes());
            }
            index = last + 1;
        }

        buffer.extend_from_slice(
            format!("trailer\n{trailer}\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
        );
        (buffer, xref_offset)
    }
}

fn parse(bytes: &[u8]) -> Document {
    Document::parse(bytes, Limits::default()).unwrap()
}

fn minimal() -> Vec<u8> {
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(2, 0, b"<< /Type /Pages /Kids [] /Count 0 >>");
    builder.finish("<< /Size 3 /Root 1 0 R >>").0
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

fn roundtrip(bytes: &[u8]) -> (Document, Vec<u8>, Document) {
    let first = parse(bytes);
    let written = first.to_bytes();
    let second = parse(&written);
    (first, written, second)
}

#[test]
fn to_bytes_minimal_document_roundtrip_returns_same_objects() {
    // Arrange
    let bytes = minimal();

    // Act
    let (first, _, second) = roundtrip(&bytes);

    // Assert
    assert_eq!(second.object_count(), first.object_count());
    for reference in [Reference::new(1, 0), Reference::new(2, 0)] {
        assert_eq!(second.get_object(reference), first.get_object(reference));
    }
    assert_eq!(second.trailer_root(), first.trailer_root());
}

#[test]
fn to_bytes_repeated_calls_returns_identical_bytes() {
    // Arrange
    let document = parse(&minimal());

    // Act
    let first = document.to_bytes();
    let second = document.to_bytes();

    // Assert
    assert_eq!(first, second);
}

#[test]
fn to_bytes_after_reparse_is_idempotent() {
    // Arrange
    let written = parse(&minimal()).to_bytes();

    // Act
    let again = parse(&written).to_bytes();

    // Assert
    assert_eq!(written, again);
}

#[test]
fn to_bytes_writes_classic_xref_and_eof() {
    // Arrange
    let bytes = minimal();

    // Act
    let written = parse(&bytes).to_bytes();

    // Assert
    assert!(written.starts_with(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n"));
    assert!(contains(&written, b"xref\n0 1\n0000000000 65535 f \n"));
    assert!(contains(&written, b"1 2\n"));
    assert!(written.ends_with(b"%%EOF\n"));
}

#[test]
fn to_bytes_startxref_points_to_xref_keyword() {
    // Arrange
    let written = parse(&minimal()).to_bytes();
    let marker = b"startxref\n";

    // Act
    let position = written
        .windows(marker.len())
        .rposition(|window| window == marker)
        .unwrap();
    let digits_start = position + marker.len();
    let digits: Vec<u8> = written[digits_start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .copied()
        .collect();
    let offset: usize = std::str::from_utf8(&digits).unwrap().parse().unwrap();

    // Assert
    assert_eq!(&written[offset..offset + 4], b"xref");
}

#[test]
fn to_bytes_flate_stream_keeps_raw_filter_and_length() {
    // Arrange
    let content = b"BT /F1 12 Tf (Flate) Tj ET";
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(content, 6);
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.stream(2, " /Filter /FlateDecode", &compressed);
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (_, written, second) = roundtrip(&bytes);

    // Assert
    let stream = second
        .get_object(Reference::new(2, 0))
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(stream.raw, compressed);
    assert_eq!(stream.data(), content);
    let expected = i64::try_from(compressed.len()).unwrap();
    assert_eq!(
        stream.dict().get("Length"),
        Some(&Object::Integer(expected))
    );
    assert!(contains(&written, b"/Filter /FlateDecode"));
}

#[test]
fn to_bytes_stream_with_duplicate_length_keeps_last_position() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.stream(2, " /Length 3 /X 1", b"abc");
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (_, written, _) = roundtrip(&bytes);

    // Assert
    assert_eq!(occurrences(&written, b"/Length"), 1);
    assert!(contains(&written, b"<< /Length 3 /X 1 >>"));
}

#[test]
fn to_bytes_flattens_prev_chain() {
    // Arrange
    let (mut bytes, base_xref) = {
        let mut builder = Builder::new();
        builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
        builder.object(2, 0, b"<< /Type /Pages /Kids [] /Count 0 >>");
        builder.finish("<< /Size 3 /Root 1 0 R >>")
    };
    let update_offset = bytes.len();
    bytes.extend_from_slice(b"3 0 obj\n<< /Note (aggiunto) >>\nendobj\n");
    let update_xref = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n3 1\n{update_offset:010} 00000 n \ntrailer\n<< /Size 4 /Root 1 0 R /Prev {base_xref} >>\nstartxref\n{update_xref}\n%%EOF\n"
        )
        .as_bytes(),
    );

    // Act
    let (first, written, second) = roundtrip(&bytes);

    // Assert
    assert_eq!(first.object_count(), 3);
    assert!(!contains(&written, b"/Prev"));
    assert_eq!(second.object_count(), 3);
    assert!(second.get_object(Reference::new(3, 0)).is_some());
}

#[test]
fn to_bytes_sparse_objects_returns_compact_xref() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(10000, 0, b"<< /Type /Pages /Kids [] /Count 0 >>");
    let bytes = builder.finish("<< /Size 10001 /Root 1 0 R >>").0;

    // Act
    let written = parse(&bytes).to_bytes();

    // Assert
    assert!(written.len() < 4096);
    assert!(contains(&written, b"xref\n0 1\n"));
    assert!(contains(&written, b"10000 1\n"));
    assert!(!contains(&written, b"0 10001"));
}

#[test]
fn to_bytes_names_escape_hash_nul_high_and_delimiters() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(
        2,
        0,
        b"<< /Hash#23Name (a) /Nul#00Name (b) /Seven#7FName (c) /High#80#FFName (d) /Delim#28Name (e) >>",
    );
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (first, written, second) = roundtrip(&bytes);

    // Assert
    assert_eq!(
        second.get_object(Reference::new(2, 0)),
        first.get_object(Reference::new(2, 0))
    );
    let expected: [&[u8]; 5] = [
        b"/Hash#23Name",
        b"/Nul#00Name",
        b"/Seven\x7FName",
        b"/High\x80\xFFName",
        b"/Delim#28Name",
    ];
    for needle in expected {
        assert!(
            contains(&written, needle),
            "manca {}",
            String::from_utf8_lossy(needle)
        );
    }
}

#[test]
fn to_bytes_strings_with_nul_and_high_bytes_use_hex() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(2, 0, b"<< /S <00FF7F> /Empty <> >>");
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (_, written, second) = roundtrip(&bytes);

    // Assert
    let dictionary = second
        .get_object(Reference::new(2, 0))
        .unwrap()
        .as_dictionary()
        .unwrap();
    assert_eq!(
        dictionary.get("S"),
        Some(&Object::String(vec![0, 0xFF, 0x7F]))
    );
    assert_eq!(dictionary.get("Empty"), Some(&Object::String(Vec::new())));
    assert!(contains(&written, b"<00FF7F>"));
    assert!(contains(&written, b"<>"));
}

#[test]
fn to_bytes_reals_never_use_exponent_or_missing_point() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    let mut body = b"<< /One 1.0 /NegZero -0.0 /Tiny 0.0000001 /Big 1".to_vec();
    body.extend(std::iter::repeat(b'0').take(308));
    body.extend_from_slice(b".0");
    let mut max_literal = b"17976931348623157".to_vec();
    max_literal.extend(std::iter::repeat(b'0').take(292));
    max_literal.extend_from_slice(b".0");
    body.extend_from_slice(b" /Max ");
    body.extend_from_slice(&max_literal);
    body.extend_from_slice(b" >>");
    builder.object(2, 0, &body);
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (first, written, second) = roundtrip(&bytes);

    // Assert
    assert_eq!(
        second.get_object(Reference::new(2, 0)),
        first.get_object(Reference::new(2, 0))
    );
    assert!(contains(&written, b"/One 1.0"));
    assert!(contains(&written, b"/NegZero -0.0"));
    assert!(contains(&written, b"/Tiny 0.0000001"));
    assert!(contains(&written, &max_literal));
}

#[test]
fn to_bytes_generation_keeps_object_header_and_xref_entry() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(3, 1, b"<< /Mark (gen) >>");
    let bytes = builder.finish("<< /Size 4 /Root 1 0 R >>").0;

    // Act
    let (_, written, second) = roundtrip(&bytes);

    // Assert
    assert!(contains(&written, b"3 1 obj"));
    assert!(contains(&written, b"00001 n"));
    assert!(second.get_object(Reference::new(3, 1)).is_some());
    assert!(second.get_object(Reference::new(3, 0)).is_none());
}

#[test]
fn to_bytes_trailer_keeps_info_id_unknown_order_and_drops_rewritten_keys() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    let bytes = builder
        .finish(
            "<< /Size 3 /Size 9 /Root 1 0 R /Info 1 0 R /ID [<01><02>] /Custom (x) /XRefStm 2 >>",
        )
        .0;

    // Act
    let written = parse(&bytes).to_bytes();
    let info = written.windows(5).position(|w| w == b"/Info").unwrap();
    let id = written.windows(3).position(|w| w == b"/ID").unwrap();
    let custom = written.windows(7).position(|w| w == b"/Custom").unwrap();

    // Assert
    assert!(contains(&written, b"/Root 1 0 R"));
    assert!(info < id && id < custom);
    assert_eq!(occurrences(&written, b"/Size"), 1);
    assert!(!contains(&written, b"/XRefStm"));
}

#[test]
fn to_bytes_root_only_document_keeps_root() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog >>");
    let bytes = builder.finish("<< /Size 2 /Root 1 0 R >>").0;

    // Act
    let (_, written, second) = roundtrip(&bytes);

    // Assert
    assert!(contains(&written, b"/Root 1 0 R"));
    assert!(contains(&written, b"/Size 2"));
    assert_eq!(second.object_count(), 1);
}

#[test]
fn to_bytes_empty_containers_roundtrip() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(2, 0, b"<< /E [] /D <<>> /S () >>");
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (first, written, second) = roundtrip(&bytes);

    // Assert
    assert_eq!(
        second.get_object(Reference::new(2, 0)),
        first.get_object(Reference::new(2, 0))
    );
    assert!(contains(&written, b"/E []"));
    assert!(contains(&written, b"/S <>"));
}

#[test]
fn to_bytes_duplicate_dictionary_keys_are_preserved_in_order() {
    // Arrange
    let mut builder = Builder::new();
    builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.object(2, 0, b"<< /A 1 /A 2 >>");
    let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

    // Act
    let (_, _, second) = roundtrip(&bytes);
    let dictionary = second
        .get_object(Reference::new(2, 0))
        .unwrap()
        .as_dictionary()
        .unwrap();

    // Assert
    assert_eq!(dictionary.len(), 2);
    assert_eq!(dictionary.get("A"), Some(&Object::Integer(2)));
}

#[test]
fn to_bytes_stream_raw_with_special_endings_roundtrips() {
    // Arrange
    let raw_forms: [&[u8]; 4] = [b"AB%", b"AB\r", b"AB\n", b"\x00A\x00"];

    for raw in raw_forms {
        let mut builder = Builder::new();
        builder.object(1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
        builder.stream(2, "", raw);
        let bytes = builder.finish("<< /Size 3 /Root 1 0 R >>").0;

        // Act
        let (_, _, second) = roundtrip(&bytes);

        // Assert
        let stream = second
            .get_object(Reference::new(2, 0))
            .unwrap()
            .as_stream()
            .unwrap();
        assert_eq!(stream.raw, raw);
        assert_eq!(stream.data(), raw);
    }
}
