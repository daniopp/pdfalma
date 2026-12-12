//! Caricamento della xref table classica e del trailer.

use crate::limits::Limits;
use crate::object::{Dictionary, Object, Reference};
use crate::parser::Cursor;
use crate::Error;
use alloc::collections::{BTreeMap, BTreeSet};

/// Finestra massima, dalla coda del file, in cui cercare `startxref`.
const STARTXREF_WINDOW: usize = 4096;

const STARTXREF_KEYWORD: &[u8] = b"startxref";

/// Carica la catena xref e restituisce entry in uso e trailer fusi.
pub(crate) fn load(
    data: &[u8],
    limits: &Limits,
) -> Result<(BTreeMap<Reference, usize>, Dictionary), Error> {
    let first = find_startxref(data, limits)?;

    let mut entries = BTreeMap::new();
    let mut trailer = Dictionary::default();
    let mut visited = BTreeSet::new();
    let mut shadowed = BTreeSet::new();
    let mut offset = first;
    let mut iterations = 0_usize;

    loop {
        if !visited.insert(offset) {
            return Err(Error::InvalidXref);
        }
        iterations += 1;

        let section = parse_section(data, offset, limits, &mut entries, &mut shadowed)?;
        trailer.extend_missing(&section);

        match section.get("Prev") {
            Some(Object::Integer(previous)) => {
                if iterations >= limits.max_prev_iterations {
                    return Err(Error::LimitExceeded);
                }
                let previous = usize::try_from(*previous).map_err(|_| Error::InvalidXref)?;
                if previous >= data.len() {
                    return Err(Error::InvalidXref);
                }
                offset = previous;
            }
            Some(_) => return Err(Error::InvalidXref),
            None => break,
        }
    }

    let entries = entries
        .into_iter()
        .map(|(object, (generation, offset))| (Reference::new(object, generation), offset))
        .collect();
    Ok((entries, trailer))
}

fn find_startxref(data: &[u8], limits: &Limits) -> Result<usize, Error> {
    let window_start = data.len().saturating_sub(STARTXREF_WINDOW);
    let tail = data.get(window_start..).ok_or(Error::InvalidXref)?;
    let index = tail
        .windows(STARTXREF_KEYWORD.len())
        .rposition(|window| window == STARTXREF_KEYWORD)
        .ok_or(Error::InvalidXref)?;

    let mut cursor = Cursor::new(data, window_start + index + STARTXREF_KEYWORD.len(), limits);
    cursor.skip_whitespace()?;
    let offset = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
    let offset = usize::try_from(offset).map_err(|_| Error::InvalidXref)?;
    if offset >= data.len() {
        return Err(Error::InvalidXref);
    }
    Ok(offset)
}

fn parse_section(
    data: &[u8],
    offset: usize,
    limits: &Limits,
    entries: &mut BTreeMap<u32, (u16, usize)>,
    shadowed: &mut BTreeSet<u32>,
) -> Result<Dictionary, Error> {
    let mut cursor = Cursor::new(data, offset, limits);
    cursor.skip_whitespace()?;

    if !cursor.starts_with(b"xref") {
        // Una sezione xref a forma di stream è un'altra fase del progetto.
        if cursor.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            return Err(Error::Unsupported);
        }
        return Err(Error::InvalidXref);
    }
    cursor
        .expect_keyword(b"xref")
        .map_err(|_| Error::InvalidXref)?;

    let mut total = 0_usize;
    loop {
        cursor.skip_whitespace()?;
        if cursor.starts_with(b"trailer") {
            break;
        }

        let first = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
        cursor.skip_whitespace()?;
        let count = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
        let first = u32::try_from(first).map_err(|_| Error::InvalidXref)?;
        let count = usize::try_from(count).map_err(|_| Error::InvalidXref)?;
        if count > limits.max_xref_entries {
            return Err(Error::LimitExceeded);
        }
        total = total.saturating_add(count);
        if total > limits.max_xref_entries {
            return Err(Error::LimitExceeded);
        }

        for index in 0..count {
            cursor.skip_whitespace()?;
            let entry_offset = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
            cursor.skip_whitespace()?;
            let generation = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
            cursor.skip_whitespace()?;
            let kind = cursor.peek().ok_or(Error::UnexpectedEndOfInput)?;
            cursor.advance(1)?;

            match kind {
                b'n' => {
                    let index = u32::try_from(index).map_err(|_| Error::LimitExceeded)?;
                    let object = first.checked_add(index).ok_or(Error::LimitExceeded)?;
                    if object == 0 {
                        return Err(Error::InvalidXref);
                    }
                    let generation = u16::try_from(generation).map_err(|_| Error::InvalidXref)?;
                    let entry_offset =
                        usize::try_from(entry_offset).map_err(|_| Error::InvalidXref)?;
                    if entry_offset >= data.len() {
                        return Err(Error::InvalidXref);
                    }
                    // La sezione più nuova vince: le entry già viste non tornano in gioco.
                    if shadowed.insert(object) {
                        entries.insert(object, (generation, entry_offset));
                    }
                }
                b'f' => {
                    let index = u32::try_from(index).map_err(|_| Error::LimitExceeded)?;
                    let object = first.checked_add(index).ok_or(Error::LimitExceeded)?;
                    // Un oggetto liberato di recente non può risorgere da sezioni più vecchie.
                    shadowed.insert(object);
                }
                _ => return Err(Error::InvalidXref),
            }
        }
    }

    cursor
        .expect_keyword(b"trailer")
        .map_err(|_| Error::InvalidXref)?;
    match cursor.parse_object(0)? {
        Object::Dictionary(dictionary) => Ok(dictionary),
        _ => Err(Error::Syntax),
    }
}
