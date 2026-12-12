//! Errori del core: tipizzati, senza allocazione e compatibili `no_std`.

use core::fmt;

/// Errore di parsing o di validazione di un documento PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// I dati finiscono prima che la struttura attesa sia completa.
    UnexpectedEndOfInput,
    /// La sintassi non rispetta la specifica PDF.
    InvalidHeader,
    /// Costrutto PDF valido ma non ancora supportato dal core.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::UnexpectedEndOfInput => "dati troncati: input terminato prima del previsto",
            Self::InvalidHeader => "header non valido: atteso il prefisso %PDF-x.y",
            Self::Unsupported => "costrutto PDF valido ma non ancora supportato",
        };
        f.write_str(message)
    }
}

impl core::error::Error for Error {}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::Error;
    use std::string::ToString;

    #[test]
    fn display_unexpected_end_of_input_returns_message() {
        // Arrange
        let error = Error::UnexpectedEndOfInput;

        // Act
        let text = error.to_string();

        // Assert
        assert!(text.contains("troncati"));
    }

    #[test]
    fn display_invalid_header_returns_magic_hint() {
        // Arrange
        let error = Error::InvalidHeader;

        // Act
        let text = error.to_string();

        // Assert
        assert!(text.contains("%PDF-"));
    }
}
