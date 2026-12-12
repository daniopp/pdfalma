//! Validazione dell'header `%PDF-x.y`.

use crate::Error;

/// Magic number iniziale di ogni documento PDF.
const MAGIC: &[u8; 5] = b"%PDF-";

/// Versione dichiarata dall'header di un documento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderVersion {
    /// Cifra principale (`x` in `%PDF-x.y`).
    pub major: u8,
    /// Cifra secondaria (`y` in `%PDF-x.y`).
    pub minor: u8,
}

/// Lunghezza minima dell'header: magic number, due cifre e il separatore.
const MIN_HEADER_LEN: usize = MAGIC.len() + 3;

pub(crate) fn parse(data: &[u8]) -> Result<HeaderVersion, Error> {
    // Il magic number si valida appena ci sono i byte per farlo: un prefisso
    // sbagliato è un errore più informativo di un input troncato.
    let prefix = data.get(..MAGIC.len()).ok_or(Error::UnexpectedEndOfInput)?;
    if prefix != MAGIC.as_slice() {
        return Err(Error::InvalidHeader);
    }

    if data.len() < MIN_HEADER_LEN {
        return Err(Error::UnexpectedEndOfInput);
    }

    let separator = data
        .get(MAGIC.len() + 1)
        .ok_or(Error::UnexpectedEndOfInput)?;
    if *separator != b'.' {
        return Err(Error::InvalidHeader);
    }

    let major = data
        .get(MAGIC.len())
        .copied()
        .ok_or(Error::UnexpectedEndOfInput)?;
    let minor = data
        .get(MAGIC.len() + 2)
        .copied()
        .ok_or(Error::UnexpectedEndOfInput)?;

    Ok(HeaderVersion {
        major: digit(major)?,
        minor: digit(minor)?,
    })
}

fn digit(byte: u8) -> Result<u8, Error> {
    match byte.checked_sub(b'0') {
        Some(value) if value < 10 => Ok(value),
        _ => Err(Error::InvalidHeader),
    }
}
