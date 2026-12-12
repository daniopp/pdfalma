#![no_std]
#![forbid(unsafe_code)]
//! Core di `PdfAlma`: parsing e riscrittura PDF in Rust puro, senza `std` e con solo `alloc`.
//!
//! Fase 2 copre header, xref table classica, trailer, oggetti indiretti e stream
//! senza filtri o con `FlateDecode`, più la riscrittura completa in un PDF
//! autonomo ([`Document::to_bytes`], xref classica). Restano fuori scope xref
//! stream, object stream, predictor, `/Length` indiretto, salvataggio
//! incrementale, cifratura e rendering: ogni costrutto non supportato
//! restituisce un [`Error`] dedicato invece di indovinare.

extern crate alloc;

mod document;
mod error;
mod filters;
mod header;
mod limits;
mod object;
mod parser;
mod writer;
mod xref;

pub use document::Document;
pub use error::Error;
pub use header::HeaderVersion;
pub use limits::Limits;
pub use object::{Dictionary, Name, Object, Reference, Stream};

/// Versione del core come `(major, minor, patch)`.
///
/// Deve restare allineata a `[workspace.package].version`; un test lo verifica.
pub const VERSION: (u32, u32, u32) = (0, 2, 0);

/// Valida il magic number `%PDF-x.y` in testa a un documento.
///
/// # Errors
///
/// Restituisce [`Error::UnexpectedEndOfInput`] se i dati finiscono prima della
/// versione, [`Error::InvalidHeader`] se il prefisso o le cifre non tornano.
pub fn check_header(data: &[u8]) -> Result<HeaderVersion, Error> {
    header::parse(data)
}

#[cfg(test)]
mod tests {
    use super::{check_header, Error, HeaderVersion, VERSION};

    #[test]
    fn check_header_valid_magic_returns_version() {
        // Arrange
        let data = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Ok(HeaderVersion { major: 1, minor: 7 }));
    }

    #[test]
    fn check_header_two_digit_version_returns_version() {
        // Arrange
        let data = b"%PDF-2.0";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Ok(HeaderVersion { major: 2, minor: 0 }));
    }

    #[test]
    fn check_header_empty_input_returns_unexpected_end() {
        // Arrange
        let data = b"";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::UnexpectedEndOfInput));
    }

    #[test]
    fn check_header_truncated_version_returns_unexpected_end() {
        // Arrange
        let data = b"%PDF-1.";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::UnexpectedEndOfInput));
    }

    #[test]
    fn check_header_missing_magic_returns_invalid_header() {
        // Arrange
        let data = b"hello world";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::InvalidHeader));
    }

    #[test]
    fn check_header_short_wrong_magic_returns_invalid_header() {
        // Arrange
        let data = b"hello";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::InvalidHeader));
    }

    #[test]
    fn check_header_missing_separator_returns_invalid_header() {
        // Arrange
        let data = b"%PDF-1717";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::InvalidHeader));
    }

    #[test]
    fn check_header_non_digit_version_returns_invalid_header() {
        // Arrange
        let data = b"%PDF-a.b";

        // Act
        let result = check_header(data);

        // Assert
        assert_eq!(result, Err(Error::InvalidHeader));
    }

    #[test]
    fn version_matches_package_version() {
        // Arrange
        let mut parts = env!("CARGO_PKG_VERSION").split('.');
        let expected = (
            parts.next().unwrap().parse::<u32>().unwrap(),
            parts.next().unwrap().parse::<u32>().unwrap(),
            parts.next().unwrap().parse::<u32>().unwrap(),
        );

        // Act
        let actual = VERSION;

        // Assert
        assert_eq!(actual, expected);
    }
}
