//! Test di integrazione del parser: fixture costruite in codice, nessun asset.

use pdf_core::{Document, Error, Limits, Object, Reference};

/// Costruttore di PDF minimi con offset xref calcolati mentre si scrive.
struct PdfBuilder {
    buffer: Vec<u8>,
    offsets: Vec<usize>,
}

/// PDF assemblato: byte finali e offset della sezione xref.
struct Finished {
    bytes: Vec<u8>,
    xref_offset: usize,
}

impl PdfBuilder {
    fn new() -> Self {
        Self {
            buffer: b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            offsets: Vec::new(),
        }
    }

    fn add_object(&mut self, body: &[u8]) {
        let number = self.offsets.len() + 1;
        self.offsets.push(self.buffer.len());
        self.buffer
            .extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        self.buffer.extend_from_slice(body);
        self.buffer.extend_from_slice(b"\nendobj\n");
    }

    fn add_stream(&mut self, dict_tail: &str, length: usize, raw: &[u8]) {
        let mut body = Vec::new();
        body.extend_from_slice(format!("<< /Length {length}{dict_tail} >>\nstream\n").as_bytes());
        body.extend_from_slice(raw);
        body.extend_from_slice(b"\nendstream");
        self.add_object(&body);
    }

    fn finish(self, make_trailer: impl FnOnce(usize) -> String) -> Finished {
        let mut buffer = self.buffer;
        let xref_offset = buffer.len();
        let count = self.offsets.len() + 1;

        buffer.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
        for offset in &self.offsets {
            buffer.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buffer.extend_from_slice(format!("trailer\n{}\n", make_trailer(xref_offset)).as_bytes());
        buffer.extend_from_slice(format!("startxref\n{xref_offset}\n%%EOF\n").as_bytes());

        Finished {
            bytes: buffer,
            xref_offset,
        }
    }
}

fn minimal_builder(stream_tail: &str, stream_content: &[u8]) -> PdfBuilder {
    let mut builder = PdfBuilder::new();
    builder.add_object(b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.add_object(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    builder.add_object(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>");
    builder.add_stream(stream_tail, stream_content.len(), stream_content);
    builder
}

fn minimal_pdf() -> Vec<u8> {
    minimal_builder("", b"BT /F1 12 Tf (Ciao) Tj ET")
        .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
        .bytes
}

fn flate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

#[test]
fn parse_minimal_document_returns_typed_objects() {
    // Arrange
    let bytes = minimal_pdf();

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Assert
    assert_eq!(document.object_count(), 4);
    assert_eq!(document.version().major, 1);
    assert_eq!(document.version().minor, 4);
    assert_eq!(document.trailer_root(), Some(Reference::new(1, 0)));

    let catalog = document.get_object(Reference::new(1, 0)).unwrap();
    let dict = catalog.as_dictionary().unwrap();
    assert_eq!(
        dict.get("Type").unwrap().as_name().unwrap().as_str(),
        "Catalog"
    );

    let page = document.get_object(Reference::new(3, 0)).unwrap();
    let page_dict = page.as_dictionary().unwrap();
    assert_eq!(
        page_dict.get("MediaBox").unwrap().as_array().unwrap().len(),
        4
    );

    let contents = document.get_object(Reference::new(4, 0)).unwrap();
    let stream = contents.as_stream().unwrap();
    assert_eq!(stream.data(), b"BT /F1 12 Tf (Ciao) Tj ET");
    assert_eq!(stream.dict().get("Length").unwrap().as_integer(), Some(25));
}

#[test]
fn parse_without_root_returns_missing_root() {
    // Arrange
    let bytes = minimal_builder("", b"x")
        .finish(|_| "<< /Size 5 >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::MissingRoot);
}

#[test]
fn parse_root_referencing_absent_object_returns_missing_object() {
    // Arrange
    let bytes = minimal_builder("", b"x")
        .finish(|_| "<< /Size 5 /Root 9 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::MissingObject);
}

fn rewrite_startxref(bytes: &mut Vec<u8>, value: usize) {
    let marker = b"startxref\n";
    let position = bytes
        .windows(marker.len())
        .rposition(|window| window == marker)
        .unwrap();
    let digits_start = position + marker.len();
    let digits_end = digits_start
        + bytes[digits_start..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
    bytes.splice(digits_start..digits_end, value.to_string().bytes());
}

#[test]
fn parse_corrupt_startxref_returns_invalid_xref() {
    // Arrange
    let mut bytes = minimal_pdf();
    let trailer = bytes
        .windows(b"trailer".len())
        .rposition(|window| window == b"trailer")
        .unwrap();
    rewrite_startxref(&mut bytes, trailer);

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::InvalidXref);
}

#[test]
fn parse_flate_stream_roundtrip_returns_decoded_bytes() {
    // Arrange
    let content = b"BT /F1 12 Tf (Flate) Tj ET";
    let compressed = flate(content);
    let bytes = minimal_builder(" /Filter /FlateDecode", &compressed)
        .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
        .bytes;

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();
    let stream = document
        .get_object(Reference::new(4, 0))
        .unwrap()
        .as_stream()
        .unwrap();

    // Assert
    assert_eq!(stream.raw, compressed);
    assert_eq!(stream.data(), content);
}

#[test]
fn parse_unknown_filter_returns_unsupported_filter() {
    // Arrange
    let bytes = minimal_builder(" /Filter /ASCIIHexDecode", b"6162")
        .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::UnsupportedFilter);
}

#[test]
fn parse_predictor_returns_unsupported_predictor() {
    // Arrange
    let compressed = flate(b"data");
    let bytes = minimal_builder(
        " /Filter /FlateDecode /DecodeParms << /Predictor 12 >>",
        &compressed,
    )
    .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
    .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::UnsupportedPredictor);
}

#[test]
fn parse_indirect_length_returns_unsupported() {
    // Arrange
    let bytes = minimal_builder(" /Length 9 0 R", b"data")
        .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::Unsupported);
}

#[test]
fn parse_stream_with_wrong_length_returns_error() {
    // Arrange
    let mut builder = PdfBuilder::new();
    builder.add_object(b"<< /Type /Catalog /Pages 2 0 R >>");
    builder.add_object(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    builder.add_object(b"<< /Type /Page /Parent 2 0 R >>");
    builder.add_stream("", 10, b"abc");
    let bytes = builder
        .finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert!(result.is_err());
}

#[test]
fn parse_object_limit_returns_limit_exceeded() {
    // Arrange
    let bytes = minimal_pdf();
    let limits = Limits {
        max_objects: 2,
        ..Limits::default()
    };

    // Act
    let result = Document::parse(&bytes, limits);

    // Assert
    assert_eq!(result.unwrap_err(), Error::LimitExceeded);
}

#[test]
fn parse_xref_entry_limit_returns_limit_exceeded() {
    // Arrange
    let bytes = minimal_pdf();
    let limits = Limits {
        max_xref_entries: 3,
        ..Limits::default()
    };

    // Act
    let result = Document::parse(&bytes, limits);

    // Assert
    assert_eq!(result.unwrap_err(), Error::LimitExceeded);
}

#[test]
fn parse_object_size_limit_returns_limit_exceeded() {
    // Arrange
    let bytes = minimal_pdf();
    let limits = Limits {
        max_object_size: 16,
        ..Limits::default()
    };

    // Act
    let result = Document::parse(&bytes, limits);

    // Assert
    assert_eq!(result.unwrap_err(), Error::LimitExceeded);
}

#[test]
fn parse_encrypted_trailer_returns_encrypted() {
    // Arrange
    let bytes = minimal_builder("", b"x")
        .finish(|_| "<< /Size 5 /Root 1 0 R /Encrypt 9 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::Encrypted);
}

#[test]
fn parse_prev_chain_merges_older_sections() {
    // Arrange
    let base = minimal_builder("", b"BT ET").finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string());
    let mut bytes = base.bytes;

    let update_offset = bytes.len();
    bytes.extend_from_slice(b"5 0 obj\n<< /Note (aggiunto) >>\nendobj\n");
    let update_xref = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n5 1\n{update_offset:010} 00000 n \ntrailer\n<< /Size 6 /Root 1 0 R /Prev {} >>\nstartxref\n{update_xref}\n%%EOF\n",
            base.xref_offset
        )
        .as_bytes(),
    );

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Assert
    assert_eq!(document.object_count(), 5);
    assert!(document.get_object(Reference::new(5, 0)).is_some());
    assert_eq!(document.trailer_root(), Some(Reference::new(1, 0)));
}

#[test]
fn parse_prev_cycle_returns_invalid_xref() {
    // Arrange
    let bytes = minimal_builder("", b"x")
        .finish(|xref| format!("<< /Size 5 /Root 1 0 R /Prev {xref} >>"))
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::InvalidXref);
}

#[test]
fn parse_truncated_prefixes_never_panics() {
    // Arrange
    let bytes = minimal_pdf();

    // Act
    let outcomes: Vec<_> = (0..bytes.len())
        .map(|length| {
            std::panic::catch_unwind(|| Document::parse(&bytes[..length], Limits::default()))
        })
        .collect();

    // Assert
    assert_eq!(outcomes.len(), bytes.len());
    assert!(
        outcomes.iter().all(Result::is_ok),
        "un prefisso troncato ha fatto panicare il parser"
    );
    assert!(Document::parse(&bytes[..bytes.len() / 2], Limits::default()).is_err());
}

#[test]
fn parse_free_entry_is_not_counted() {
    // Arrange
    let bytes = minimal_pdf();

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Assert
    assert!(document.get_object(Reference::new(0, 65535)).is_none());
    assert_eq!(document.object_count(), 4);
    assert!(document.trailer().get("Size").is_some());
}

#[test]
fn parse_rejects_wrong_object_header_at_xref_offset() {
    // Arrange
    let mut bytes = minimal_pdf();
    let marker = b"1 0 obj";
    let position = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap();
    bytes[position] = b'2';

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::InvalidXref);
}

#[test]
fn get_object_without_reference_returns_none() {
    // Arrange
    let bytes = minimal_pdf();
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Act
    let missing = document.get_object(Reference::new(42, 0));

    // Assert
    assert!(missing.is_none());
}

#[test]
fn object_accessors_return_none_for_other_types() {
    // Arrange
    let bytes = minimal_pdf();
    let document = Document::parse(&bytes, Limits::default()).unwrap();
    let catalog = document.get_object(Reference::new(1, 0)).unwrap();

    // Act
    let as_array = catalog.as_array();
    let as_name = catalog.as_name();

    // Assert
    assert!(as_array.is_none());
    assert!(as_name.is_none());
    assert!(matches!(catalog, Object::Dictionary(_)));
}

#[test]
fn parse_prev_chain_reused_generation_returns_newest_object() {
    // Arrange
    let base = minimal_builder("", b"BT ET").finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string());
    let mut bytes = base.bytes;

    let update_offset = bytes.len();
    bytes.extend_from_slice(b"3 1 obj\n<< /Type /Page /Mark (nuovo) >>\nendobj\n");
    let update_xref = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n3 1\n{update_offset:010} 00001 n \ntrailer\n<< /Size 5 /Root 1 0 R /Prev {} >>\nstartxref\n{update_xref}\n%%EOF\n",
            base.xref_offset
        )
        .as_bytes(),
    );

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Assert
    assert_eq!(document.object_count(), 4);
    assert!(document.get_object(Reference::new(3, 0)).is_none());
    let updated = document.get_object(Reference::new(3, 1)).unwrap();
    let mark = updated.as_dictionary().unwrap().get("Mark").unwrap();
    assert_eq!(mark, &Object::String(b"nuovo".to_vec()));
}

#[test]
fn parse_prev_chain_free_entry_shadows_older_object() {
    // Arrange
    let base = minimal_builder("", b"BT ET").finish(|_| "<< /Size 5 /Root 1 0 R >>".to_string());
    let mut bytes = base.bytes;

    let update_xref = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n4 1\n0000000000 00001 f \ntrailer\n<< /Size 5 /Root 1 0 R /Prev {} >>\nstartxref\n{update_xref}\n%%EOF\n",
            base.xref_offset
        )
        .as_bytes(),
    );

    // Act
    let document = Document::parse(&bytes, Limits::default()).unwrap();

    // Assert
    assert_eq!(document.object_count(), 3);
    assert!(document.get_object(Reference::new(4, 0)).is_none());
}

#[test]
fn parse_object_zero_in_use_returns_invalid_xref() {
    // Arrange
    let mut bytes = minimal_pdf();
    let marker = b"0000000000 65535 f";
    let position = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap();
    bytes[position + marker.len() - 1] = b'n';

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::InvalidXref);
}

#[test]
fn parse_real_overflowing_to_infinity_returns_limit_exceeded() {
    // Arrange
    let mut body = b"<< /V ".to_vec();
    body.extend(std::iter::repeat(b'9').take(400));
    body.extend_from_slice(b".0 >>");
    let mut builder = PdfBuilder::new();
    builder.add_object(&body);
    let bytes = builder
        .finish(|_| "<< /Size 2 /Root 1 0 R >>".to_string())
        .bytes;

    // Act
    let result = Document::parse(&bytes, Limits::default());

    // Assert
    assert_eq!(result.unwrap_err(), Error::LimitExceeded);
}
