//! Serializzazione deterministica del modello in un PDF con xref classica.

use crate::document::Document;
use crate::object::{Dictionary, Name, Object, Reference, Stream};
use crate::parser::{is_delimiter, is_whitespace};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};

const HEX: &[u8; 16] = b"0123456789ABCDEF";

pub(crate) fn to_bytes(document: &Document) -> Vec<u8> {
    let mut out = Vec::new();
    let version = document.header();
    push(
        &mut out,
        format_args!("%PDF-{}.{}\n", version.major, version.minor),
    );
    out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");

    let mut offsets: BTreeMap<Reference, usize> = BTreeMap::new();
    for (reference, object) in document.objects() {
        // L'oggetto 0 è sempre libero e il parser non lo produce in uso.
        debug_assert_ne!(reference.object, 0, "oggetto 0 serializzato come in uso");
        offsets.insert(*reference, out.len());
        push(
            &mut out,
            format_args!("{} {} obj\n", reference.object, reference.generation),
        );
        write_object(&mut out, object);
        out.extend_from_slice(b"\nendobj\n");
    }

    let xref_offset = out.len();
    write_xref(&mut out, &offsets);
    write_trailer(&mut out, document, &offsets);
    push(&mut out, format_args!("startxref\n{xref_offset}\n%%EOF\n"));
    out
}

fn push(out: &mut Vec<u8>, args: fmt::Arguments<'_>) {
    // Scrivere su un `Vec` non può fallire.
    let mut buffer = Buffer(out);
    let _ = buffer.write_fmt(args);
}

/// Adattatore `fmt::Write` per accodare testo a un `Vec<u8>` in `no_std`.
struct Buffer<'a>(&'a mut Vec<u8>);

impl fmt::Write for Buffer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

fn write_object(out: &mut Vec<u8>, object: &Object) {
    match object {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Bool(true) => out.extend_from_slice(b"true"),
        Object::Bool(false) => out.extend_from_slice(b"false"),
        Object::Integer(value) => push(out, format_args!("{value}")),
        Object::Real(value) => out.extend_from_slice(format_real(*value).as_bytes()),
        Object::Name(name) => {
            out.push(b'/');
            write_name(out, name.as_str());
        }
        Object::String(bytes) => write_hex_string(out, bytes),
        Object::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                write_object(out, item);
            }
            out.push(b']');
        }
        Object::Dictionary(dictionary) => write_dictionary(out, dictionary),
        Object::Reference(reference) => push(
            out,
            format_args!("{} {} R", reference.object, reference.generation),
        ),
        Object::Stream(stream) => write_stream(out, stream),
    }
}

fn write_dictionary(out: &mut Vec<u8>, dictionary: &Dictionary) {
    out.extend_from_slice(b"<<");
    for (name, value) in dictionary.iter() {
        out.push(b' ');
        out.push(b'/');
        write_name(out, name.as_str());
        out.push(b' ');
        write_object(out, value);
    }
    out.extend_from_slice(b" >>");
}

fn write_stream(out: &mut Vec<u8>, stream: &Stream) {
    write_dictionary(out, &stream_dictionary(stream));
    out.extend_from_slice(b"\nstream\n");
    out.extend_from_slice(&stream.raw);
    out.extend_from_slice(b"\nendstream");
}

/// Dizionario dello stream con `/Length` corretto in place, senza duplicati.
fn stream_dictionary(stream: &Stream) -> Dictionary {
    let length = i64::try_from(stream.raw.len()).unwrap_or(i64::MAX);
    let total = stream
        .dict
        .iter()
        .filter(|(name, _)| name.as_str() == "Length")
        .count();
    let mut entries = Vec::new();
    let mut seen = 0_usize;
    for (name, value) in stream.dict.iter() {
        if name.as_str() == "Length" {
            seen += 1;
            if seen == total {
                entries.push((name.clone(), Object::Integer(length)));
            }
            continue;
        }
        entries.push((name.clone(), value.clone()));
    }
    if total == 0 {
        entries.push((Name::new(String::from("Length")), Object::Integer(length)));
    }
    Dictionary::new(entries)
}

fn format_real(value: f64) -> String {
    // Il parser rifiuta i reali non finiti: qui sono solo un errore interno.
    debug_assert!(value.is_finite(), "reale non finito nel modello");
    let mut text = format!("{value}");
    if !text.contains('.') {
        text.push_str(".0");
    }
    text
}

fn write_name(out: &mut Vec<u8>, text: &str) {
    for character in text.chars() {
        match u8::try_from(u32::from(character)) {
            Ok(byte) if byte != b'#' && is_regular(byte) => out.push(byte),
            Ok(byte) => write_escape(out, byte),
            Err(_) => {
                // Fuori da Latin-1 resta solo l'escape dei byte UTF-8.
                let mut buffer = [0_u8; 4];
                for byte in character.encode_utf8(&mut buffer).as_bytes() {
                    write_escape(out, *byte);
                }
            }
        }
    }
}

fn is_regular(byte: u8) -> bool {
    !is_whitespace(byte) && !is_delimiter(byte)
}

fn write_escape(out: &mut Vec<u8>, byte: u8) {
    out.push(b'#');
    push_hex_byte(out, byte);
}

fn write_hex_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'<');
    for byte in bytes {
        push_hex_byte(out, *byte);
    }
    out.push(b'>');
}

fn push_hex_byte(out: &mut Vec<u8>, byte: u8) {
    out.push(HEX[usize::from(byte >> 4)]);
    out.push(HEX[usize::from(byte & 0x0F)]);
}

fn write_xref(out: &mut Vec<u8>, offsets: &BTreeMap<Reference, usize>) {
    out.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \n");

    // Una sottosezione per ogni run contiguo di object number.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for reference in offsets.keys() {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == reference.object => *last = reference.object,
            _ => runs.push((reference.object, reference.object)),
        }
    }

    for (first, last) in runs {
        push(out, format_args!("{} {}\n", first, last - first + 1));
        for (reference, offset) in offsets.range(Reference::new(first, 0)..) {
            if reference.object > last {
                break;
            }
            push(
                out,
                format_args!("{offset:010} {:05} n \n", reference.generation),
            );
        }
    }
}

fn write_trailer(out: &mut Vec<u8>, document: &Document, offsets: &BTreeMap<Reference, usize>) {
    out.extend_from_slice(b"trailer\n<<");
    let root = document.root();
    push(
        out,
        format_args!(" /Root {} {} R", root.object, root.generation),
    );

    for (name, value) in document.trailer_dictionary().iter() {
        if matches!(
            name.as_str(),
            "Root" | "Size" | "Prev" | "XRefStm" | "Encrypt"
        ) {
            continue;
        }
        out.push(b' ');
        out.push(b'/');
        write_name(out, name.as_str());
        out.push(b' ');
        write_object(out, value);
    }

    let size = offsets
        .keys()
        .next_back()
        .map_or(1_u64, |reference| u64::from(reference.object) + 1);
    push(out, format_args!(" /Size {size} >>\n"));
}
