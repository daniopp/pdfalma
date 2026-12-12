//! C ABI di `PdfAlma`: unico contratto verso server, desktop, web e mobile.
//!
//! Nessuna funzione di questa crate può propagare un panico oltre il confine C:
//! ogni entry point intercetta i panici con `catch_unwind` e mantiene il proprio
//! contratto con un fallback sicuro (stato esplicito, stringa statica o no-op).
//! I messaggi leggibili vivono in un thread-local e sono validi fino alla
//! chiamata successiva che li sostituisce o li azzera.

use core::ffi::c_char;
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Versione della ABI in formato `MAJOR.MINOR.PATCH`, terminata da NUL.
///
/// Deve restare allineata alla versione del workspace: un test lo verifica.
const VERSION_TEXT: &CStr = c"0.1.0";

/// Testo statico restituito da [`pdfalma_last_error`] se lo stato non è leggibile.
const UNAVAILABLE_STATE_TEXT: &CStr = c"errore interno: stato dell'errore non disponibile";

/// Esito di una chiamata della C ABI; i valori interi sono parte del contratto.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Chiamata riuscita.
    Ok = 0,
    /// Argomenti non validi (per esempio puntatore nullo).
    InvalidArgument = 1,
    /// Input terminato prima della struttura attesa.
    Truncated = 2,
    /// Sintassi dell'header non conforme alla specifica PDF.
    InvalidHeader = 3,
    /// Costrutto valido ma non ancora supportato.
    Unsupported = 4,
    /// Errore interno, incluso un panico intercettato al confine C.
    InternalError = 5,
}

impl From<pdf_core::Error> for Status {
    fn from(error: pdf_core::Error) -> Self {
        match error {
            pdf_core::Error::UnexpectedEndOfInput => Self::Truncated,
            pdf_core::Error::InvalidHeader => Self::InvalidHeader,
            pdf_core::Error::Unsupported => Self::Unsupported,
            _ => Self::InternalError,
        }
    }
}

thread_local! {
    /// Ultimo messaggio del thread corrente, sempre terminato da NUL.
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

/// Restituisce la versione della ABI come stringa statica e terminata da NUL.
///
/// Il puntatore non è mai nullo e resta valido per tutta la durata del processo.
/// Un panico interno non cambia il risultato: viene restituita comunque
/// `VERSION_TEXT`, che è costante e quindi sempre valida.
#[no_mangle]
pub extern "C" fn pdfalma_version() -> *const c_char {
    if let Ok(pointer) = catch_unwind(AssertUnwindSafe(|| VERSION_TEXT.as_ptr())) {
        pointer
    } else {
        VERSION_TEXT.as_ptr()
    }
}

/// Restituisce l'ultimo messaggio del thread corrente, o NULL se non c'è errore.
///
/// Il puntatore resta valido fino alla chiamata successiva che sostituisce o
/// azzera l'errore sullo stesso thread. Se lo stato thread-locale non è
/// leggibile (panico intercettato al confine), restituisce una stringa statica
/// di errore: `NULL` significa sempre e solo "nessun errore".
#[no_mangle]
pub extern "C" fn pdfalma_last_error() -> *const c_char {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        LAST_ERROR.with(|slot| {
            slot.borrow()
                .as_ref()
                .map_or(std::ptr::null(), |text| text.as_ptr())
        })
    }));

    if let Ok(pointer) = outcome {
        pointer
    } else {
        UNAVAILABLE_STATE_TEXT.as_ptr()
    }
}

/// Azzera l'ultimo messaggio del thread corrente.
///
/// Se lo stato thread-locale non è scrivibile (panico intercettato al confine)
/// la chiamata è un no-op: l'errore precedente resta invariato.
#[no_mangle]
pub extern "C" fn pdfalma_clear_error() {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        LAST_ERROR.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }));

    if outcome.is_err() {
        // Il contratto `void` non ha un canale per segnalare il panico.
    }
}

/// Valida il magic number `%PDF-x.y`; nessun oggetto PDF viene interpretato.
///
/// # Safety
///
/// Se `len` è maggiore di zero, `data` deve puntare a `len` byte leggibili.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_check_header(data: *const u8, len: usize) -> Status {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if data.is_null() {
            record_error("argomento non valido: puntatore ai dati nullo");
            return Status::InvalidArgument;
        }

        // SAFETY: il contratto della funzione garantisce `len` byte leggibili.
        let buffer = unsafe { std::slice::from_raw_parts(data, len) };
        match pdf_core::check_header(buffer) {
            Ok(_header) => Status::Ok,
            Err(error) => {
                record_error(&error.to_string());
                Status::from(error)
            }
        }
    }));

    if let Ok(status) = outcome {
        status
    } else {
        record_error("errore interno: panico intercettato al confine C");
        Status::InternalError
    }
}

fn record_error(message: &str) {
    // Un messaggio con NUL interno è impossibile: i testi sono costanti interne.
    let Ok(text) = CString::new(message) else {
        return;
    };

    // Anche la scrittura dell'errore non deve poter propagare un panico a C.
    let _outcome = catch_unwind(AssertUnwindSafe(|| {
        LAST_ERROR.with(|slot| {
            *slot.borrow_mut() = Some(text);
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::{
        pdfalma_check_header, pdfalma_clear_error, pdfalma_last_error, pdfalma_version,
        record_error, Status, LAST_ERROR, UNAVAILABLE_STATE_TEXT, VERSION_TEXT,
    };
    use std::ffi::CStr;

    #[test]
    fn version_is_stable_and_valid_across_calls() {
        // Arrange
        let first = pdfalma_version();

        // Act
        let _ = unsafe { pdfalma_check_header(b"hello".as_ptr(), 5) };
        let second = pdfalma_version();

        // Assert
        assert!(!first.is_null());
        assert_eq!(first, second);
        assert_eq!(unsafe { CStr::from_ptr(second) }, VERSION_TEXT);
    }

    #[test]
    fn last_error_returns_static_fallback_when_state_is_borrowed() {
        // Arrange
        pdfalma_clear_error();

        // Act
        let pointer = LAST_ERROR.with(|slot| {
            let _guard = slot.borrow_mut();
            pdfalma_last_error()
        });

        // Assert
        assert_eq!(unsafe { CStr::from_ptr(pointer) }, UNAVAILABLE_STATE_TEXT);
    }

    #[test]
    fn clear_error_is_noop_when_state_is_borrowed() {
        // Arrange
        record_error("errore di prova");

        // Act
        LAST_ERROR.with(|slot| {
            let _guard = slot.borrow_mut();
            pdfalma_clear_error();
        });

        // Assert
        let message = unsafe { CStr::from_ptr(pdfalma_last_error()) };
        assert!(message.to_str().unwrap().contains("errore di prova"));
    }

    #[test]
    fn last_error_recovers_after_caught_panic() {
        // Arrange
        pdfalma_clear_error();
        LAST_ERROR.with(|slot| {
            let _guard = slot.borrow_mut();
            let _ = pdfalma_last_error();
        });

        // Act
        let pointer = pdfalma_last_error();

        // Assert
        assert!(pointer.is_null());
    }

    #[test]
    fn check_header_keeps_status_and_previous_error_when_state_is_borrowed() {
        // Arrange
        record_error("errore precedente");
        let data = b"hello";

        // Act
        let status = LAST_ERROR.with(|slot| {
            let _guard = slot.borrow_mut();
            unsafe { pdfalma_check_header(data.as_ptr(), data.len()) }
        });

        // Assert
        assert_eq!(status, Status::InvalidHeader);
        let message = unsafe { CStr::from_ptr(pdfalma_last_error()) };
        assert!(message.to_str().unwrap().contains("errore precedente"));
    }

    #[test]
    fn version_returns_nul_terminated_package_version() {
        // Arrange
        let expected = env!("CARGO_PKG_VERSION");

        // Act
        // SAFETY: il puntatore restituito è statico e terminato da NUL.
        let actual = unsafe { CStr::from_ptr(pdfalma_version()) }
            .to_str()
            .unwrap();

        // Assert
        assert_eq!(actual, expected);
    }

    #[test]
    fn version_matches_core_version() {
        // Arrange
        let (major, minor, patch) = pdf_core::VERSION;
        let expected = format!("{major}.{minor}.{patch}");

        // Act
        // SAFETY: il puntatore restituito è statico e terminato da NUL.
        let actual = unsafe { CStr::from_ptr(pdfalma_version()) }
            .to_str()
            .unwrap();

        // Assert
        assert_eq!(actual, expected);
    }

    #[test]
    fn check_header_valid_input_returns_ok() {
        // Arrange
        let data = b"%PDF-1.7\n";

        // Act
        let status = unsafe { pdfalma_check_header(data.as_ptr(), data.len()) };

        // Assert
        assert_eq!(status, Status::Ok);
    }

    #[test]
    fn check_header_truncated_input_returns_truncated() {
        // Arrange
        pdfalma_clear_error();
        let data = b"%PDF-";

        // Act
        let status = unsafe { pdfalma_check_header(data.as_ptr(), data.len()) };

        // Assert
        assert_eq!(status, Status::Truncated);
    }

    #[test]
    fn check_header_invalid_input_sets_last_error() {
        // Arrange
        pdfalma_clear_error();
        let data = b"hello";

        // Act
        let status = unsafe { pdfalma_check_header(data.as_ptr(), data.len()) };

        // Assert
        assert_eq!(status, Status::InvalidHeader);
        let message = unsafe { CStr::from_ptr(pdfalma_last_error()) };
        assert!(message.to_str().unwrap().contains("header non valido"));
    }

    #[test]
    fn check_header_null_pointer_returns_invalid_argument() {
        // Arrange
        pdfalma_clear_error();

        // Act
        let status = unsafe { pdfalma_check_header(std::ptr::null(), 0) };

        // Assert
        assert_eq!(status, Status::InvalidArgument);
        let message = unsafe { CStr::from_ptr(pdfalma_last_error()) };
        assert!(message.to_str().unwrap().contains("puntatore"));
    }

    #[test]
    fn last_error_after_clear_returns_null() {
        // Arrange
        let data = b"hello";
        let _ = unsafe { pdfalma_check_header(data.as_ptr(), data.len()) };

        // Act
        pdfalma_clear_error();

        // Assert
        assert!(pdfalma_last_error().is_null());
    }
}
