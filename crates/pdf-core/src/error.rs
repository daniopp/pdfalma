//! Errori del core: tipizzati, senza allocazione e compatibili `no_std`.

use core::fmt;

/// Errore di parsing o di validazione di un documento PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// I dati finiscono prima che la struttura attesa sia completa.
    UnexpectedEndOfInput,
    /// Il magic number iniziale manca o la versione non è leggibile.
    InvalidHeader,
    /// La sintassi di un oggetto o di un token non rispetta la specifica PDF.
    Syntax,
    /// La tabella xref o il puntatore `startxref` non sono coerenti.
    InvalidXref,
    /// Un riferimento punta a un oggetto assente nel documento.
    MissingObject,
    /// Il trailer non contiene un `/Root` valido.
    MissingRoot,
    /// Costrutto PDF valido ma non ancora supportato dal core.
    Unsupported,
    /// Il trailer richiede la decifratura, fuori scope in questa fase.
    Encrypted,
    /// Il filtro dichiarato dallo stream non è implementato.
    UnsupportedFilter,
    /// Il predictor PNG/TIFF dichiarato da `/DecodeParms` non è implementato.
    UnsupportedPredictor,
    /// Un limite anti-bomba è stato superato.
    LimitExceeded,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::UnexpectedEndOfInput => "dati troncati: input terminato prima del previsto",
            Self::InvalidHeader => "header non valido: atteso il prefisso %PDF-x.y",
            Self::Syntax => "sintassi non valida: oggetto o token fuori specifica",
            Self::InvalidXref => "tabella xref non valida o incoerente",
            Self::MissingObject => "oggetto mancante: il riferimento non esiste nel documento",
            Self::MissingRoot => "trailer senza /Root valido",
            Self::Unsupported => "costrutto PDF valido ma non ancora supportato",
            Self::Encrypted => "documento cifrato: la decifratura non è supportata",
            Self::UnsupportedFilter => "filtro di stream non supportato",
            Self::UnsupportedPredictor => "predictor di /DecodeParms non supportato",
            Self::LimitExceeded => "limite anti-bomba superato",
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

    #[test]
    fn display_invalid_xref_mentions_xref() {
        // Arrange
        let error = Error::InvalidXref;

        // Act
        let text = error.to_string();

        // Assert
        assert!(text.contains("xref"));
    }

    #[test]
    fn display_limit_exceeded_mentions_limit() {
        // Arrange
        let error = Error::LimitExceeded;

        // Act
        let text = error.to_string();

        // Assert
        assert!(text.contains("limite"));
    }

    #[test]
    fn display_encrypted_mentions_decryption() {
        // Arrange
        let error = Error::Encrypted;

        // Act
        let text = error.to_string();

        // Assert
        assert!(text.contains("cifratura"));
    }
}
