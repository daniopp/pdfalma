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
const VERSION_TEXT: &CStr = c"0.2.0";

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
    /// Parsing fallito: input non valido o costrutto non supportato.
    ParseError = 6,
}

impl From<pdf_core::Error> for Status {
    fn from(error: pdf_core::Error) -> Self {
        match error {
            pdf_core::Error::UnexpectedEndOfInput => Self::Truncated,
            pdf_core::Error::InvalidHeader => Self::InvalidHeader,
            pdf_core::Error::Unsupported => Self::Unsupported,
            pdf_core::Error::Syntax
            | pdf_core::Error::InvalidXref
            | pdf_core::Error::MissingObject
            | pdf_core::Error::MissingRoot
            | pdf_core::Error::Encrypted
            | pdf_core::Error::UnsupportedFilter
            | pdf_core::Error::UnsupportedPredictor
            | pdf_core::Error::LimitExceeded => Self::ParseError,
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

/// Handle opaco a un documento PDF aperto.
///
/// Il chiamante C vede solo un puntatore: la struttura non è ispezionabile.
#[allow(non_camel_case_types)]
pub struct pdfalma_document {
    document: pdf_core::Document,
}

/// Apre un documento dai byte in memoria e scrive l'handle in `out_document`.
///
/// In caso di errore `*out_document` resta `NULL` e `pdfalma_last_error`
/// contiene il dettaglio. L'handle va chiuso con [`pdfalma_document_close`].
///
/// # Safety
///
/// Se `len` è maggiore di zero, `data` deve puntare a `len` byte leggibili;
/// `out_document` deve puntare a memoria scrivibile.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_document_open(
    data: *const u8,
    len: usize,
    out_document: *mut *mut pdfalma_document,
) -> Status {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if out_document.is_null() {
            record_error("argomento non valido: puntatore al risultato nullo");
            return Status::InvalidArgument;
        }
        // SAFETY: `out_document` non è nullo e il chiamante garantisce la scrittura.
        unsafe { *out_document = std::ptr::null_mut() };

        if data.is_null() {
            record_error("argomento non valido: puntatore ai dati nullo");
            return Status::InvalidArgument;
        }

        // SAFETY: il contratto della funzione garantisce `len` byte leggibili.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        match pdf_core::Document::parse(bytes, pdf_core::Limits::default()) {
            Ok(document) => {
                let handle = Box::into_raw(Box::new(pdfalma_document { document }));
                // SAFETY: `out_document` è stato validato sopra.
                unsafe { *out_document = handle };
                Status::Ok
            }
            Err(error) => {
                record_error(&error.to_string());
                Status::ParseError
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

/// Scrive in `out_count` il numero di oggetti indiretti del documento.
///
/// # Safety
///
/// `document` deve essere un handle di [`pdfalma_document_open`] non ancora
/// chiuso; `out_count` deve puntare a memoria scrivibile.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_document_object_count(
    document: *const pdfalma_document,
    out_count: *mut u64,
) -> Status {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if document.is_null() || out_count.is_null() {
            record_error("argomento non valido: handle o puntatore al conteggio nullo");
            return Status::InvalidArgument;
        }

        // SAFETY: handle valido e non chiuso per contratto.
        let document = unsafe { &*document };
        let Ok(count) = u64::try_from(document.document.object_count()) else {
            record_error("errore interno: conteggio oggetti fuori intervallo");
            return Status::InternalError;
        };

        // SAFETY: `out_count` è stato validato sopra.
        unsafe { *out_count = count };
        Status::Ok
    }));

    if let Ok(status) = outcome {
        status
    } else {
        record_error("errore interno: panico intercettato al confine C");
        Status::InternalError
    }
}

/// Chiude il documento e libera l'handle; `NULL` è un no-op riuscito.
///
/// # Safety
///
/// `document` deve provenire da [`pdfalma_document_open`] e non deve essere
/// stato già chiuso: dopo la chiamata il puntatore non è più valido.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_document_close(document: *mut pdfalma_document) -> Status {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if document.is_null() {
            return Status::Ok;
        }
        // SAFETY: handle restituito da `pdfalma_document_open` e chiuso una volta.
        drop(unsafe { Box::from_raw(document) });
        Status::Ok
    }));

    if let Ok(status) = outcome {
        status
    } else {
        record_error("errore interno: panico intercettato al confine C");
        Status::InternalError
    }
}

/// Riscrive il documento in un PDF autonomo con xref classica.
///
/// Scrive in `out_data`/`out_len` un buffer posseduto dal chiamante: va liberato
/// con [`pdfalma_buffer_free`] passando lo stesso `len`, e resta valido anche
/// dopo [`pdfalma_document_close`]. In errore entrambi gli out-param sono azzerati.
///
/// # Safety
///
/// `document` deve essere un handle di [`pdfalma_document_open`] non ancora
/// chiuso; `out_data` e `out_len` devono puntare a memoria scrivibile.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_document_write(
    document: *const pdfalma_document,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> Status {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // Gli out-param validi si azzerano subito, anche se l'altro è nullo.
        // SAFETY: ogni out-param non nullo punta a memoria scrivibile per contratto.
        unsafe {
            if !out_len.is_null() {
                *out_len = 0;
            }
            if !out_data.is_null() {
                *out_data = std::ptr::null_mut();
            }
        }

        if out_data.is_null() || out_len.is_null() {
            record_error("argomento non valido: puntatore al risultato nullo");
            return Status::InvalidArgument;
        }

        if document.is_null() {
            record_error("argomento non valido: handle nullo");
            return Status::InvalidArgument;
        }

        // SAFETY: handle valido e non chiuso per contratto.
        let document = unsafe { &*document };
        let bytes: Box<[u8]> = document.document.to_bytes().into_boxed_slice();
        let len = bytes.len();
        let data = Box::into_raw(bytes).cast::<u8>();

        // SAFETY: gli out-param sono scrivibili per contratto.
        unsafe {
            *out_data = data;
            *out_len = len;
        }
        Status::Ok
    }));

    if let Ok(status) = outcome {
        status
    } else {
        record_error("errore interno: panico intercettato al confine C");
        Status::InternalError
    }
}

/// Libera un buffer restituito da [`pdfalma_document_write`].
///
/// `len` deve essere esattamente il valore scritto dalla `write`: un `len`
/// diverso corrompe l'allocatore. Il buffer non va liberato con `free()` della
/// libc; un puntatore `NULL` è un no-op riuscito.
///
/// # Safety
///
/// `data` deve provenire da [`pdfalma_document_write`] con lo stesso `len` e non
/// deve essere stato già liberato.
#[no_mangle]
pub unsafe extern "C" fn pdfalma_buffer_free(data: *mut u8, len: usize) {
    if data.is_null() {
        return;
    }

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: buffer restituito da `pdfalma_document_write` e liberato una volta.
        let slice = std::ptr::slice_from_raw_parts_mut(data, len);
        drop(unsafe { Box::from_raw(slice) });
    }));

    if outcome.is_err() {
        // Il contratto `void` non ha un canale per segnalare il panico.
    }
}

fn record_error(message: &str) {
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
        pdfalma_buffer_free, pdfalma_check_header, pdfalma_clear_error, pdfalma_document_close,
        pdfalma_document_object_count, pdfalma_document_open, pdfalma_document_write,
        pdfalma_last_error, pdfalma_version, record_error, Status, LAST_ERROR,
        UNAVAILABLE_STATE_TEXT, VERSION_TEXT,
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

    /// PDF minimo (2 oggetti) costruito in codice, con offset xref calcolati.
    fn minimal_pdf() -> Vec<u8> {
        let bodies: [&[u8]; 2] = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Kids [] /Count 0 >>",
        ];

        let mut buffer: Vec<u8> = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in bodies.iter().enumerate() {
            offsets.push(buffer.len());
            buffer.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            buffer.extend_from_slice(body);
            buffer.extend_from_slice(b"\nendobj\n");
        }

        let xref = buffer.len();
        buffer.extend_from_slice(format!("xref\n0 {}\n", bodies.len() + 1).as_bytes());
        buffer.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            buffer.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buffer.extend_from_slice(b"trailer\n<< /Size 3 /Root 1 0 R >>\n");
        buffer.extend_from_slice(format!("startxref\n{xref}\n%%EOF\n").as_bytes());
        buffer
    }

    #[test]
    fn document_open_count_close_roundtrip_returns_statuses() {
        // Arrange
        let bytes = minimal_pdf();
        let mut document: *mut super::pdfalma_document = std::ptr::null_mut();
        let mut count = 0_u64;

        // Act
        let open = unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), &mut document) };
        let counted = unsafe { pdfalma_document_object_count(document, &mut count) };
        let closed = unsafe { pdfalma_document_close(document) };

        // Assert
        assert_eq!(open, Status::Ok);
        assert!(!document.is_null());
        assert_eq!(counted, Status::Ok);
        assert_eq!(count, 2);
        assert_eq!(closed, Status::Ok);
    }

    #[test]
    fn document_open_with_null_out_returns_invalid_argument() {
        // Arrange
        let bytes = minimal_pdf();

        // Act
        let status =
            unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), std::ptr::null_mut()) };

        // Assert
        assert_eq!(status, Status::InvalidArgument);
    }

    #[test]
    fn document_open_with_null_data_returns_invalid_argument_and_null_handle() {
        // Arrange
        let mut document: *mut super::pdfalma_document =
            std::ptr::NonNull::<super::pdfalma_document>::dangling().as_ptr();

        // Act
        let status = unsafe { pdfalma_document_open(std::ptr::null(), 0, &mut document) };

        // Assert
        assert_eq!(status, Status::InvalidArgument);
        assert!(document.is_null());
    }

    #[test]
    fn document_open_invalid_input_returns_parse_error_with_last_error() {
        // Arrange
        pdfalma_clear_error();
        let bytes = b"not a pdf";
        let mut document: *mut super::pdfalma_document = std::ptr::null_mut();

        // Act
        let status = unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), &mut document) };

        // Assert
        assert_eq!(status, Status::ParseError);
        assert!(document.is_null());
        let message = unsafe { CStr::from_ptr(pdfalma_last_error()) };
        assert!(message.to_str().unwrap().contains("header"));
    }

    #[test]
    fn document_object_count_with_null_handle_returns_invalid_argument() {
        // Arrange
        let mut count = 0_u64;

        // Act
        let status = unsafe { pdfalma_document_object_count(std::ptr::null(), &mut count) };

        // Assert
        assert_eq!(status, Status::InvalidArgument);
        assert_eq!(count, 0);
    }

    #[test]
    fn document_object_count_with_null_out_returns_invalid_argument() {
        // Arrange
        let bytes = minimal_pdf();
        let mut document: *mut super::pdfalma_document = std::ptr::null_mut();
        let opened = unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), &mut document) };

        // Act
        let status = unsafe { pdfalma_document_object_count(document, std::ptr::null_mut()) };

        // Assert
        assert_eq!(opened, Status::Ok);
        assert_eq!(status, Status::InvalidArgument);
        assert_eq!(unsafe { pdfalma_document_close(document) }, Status::Ok);
    }

    #[test]
    fn document_close_null_returns_ok() {
        // Arrange
        let document: *mut super::pdfalma_document = std::ptr::null_mut();

        // Act
        let status = unsafe { pdfalma_document_close(document) };

        // Assert
        assert_eq!(status, Status::Ok);
    }

    #[test]
    fn document_write_then_reparse_returns_same_object_count() {
        // Arrange
        let bytes = minimal_pdf();
        let mut document: *mut super::pdfalma_document = std::ptr::null_mut();
        let opened = unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), &mut document) };
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut len = 0_usize;

        // Act
        let written = unsafe { pdfalma_document_write(document, &mut data, &mut len) };
        let mut reparsed: *mut super::pdfalma_document = std::ptr::null_mut();
        let reopened = unsafe { pdfalma_document_open(data, len, &mut reparsed) };
        let mut count = 0_u64;
        let counted = unsafe { pdfalma_document_object_count(reparsed, &mut count) };
        let payload = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();

        // Assert
        assert_eq!(opened, Status::Ok);
        assert_eq!(written, Status::Ok);
        assert!(!data.is_null());
        assert!(payload.starts_with(b"%PDF-1.4"));
        assert_eq!(reopened, Status::Ok);
        assert_eq!(counted, Status::Ok);
        assert_eq!(count, 2);

        unsafe {
            pdfalma_document_close(reparsed);
            pdfalma_buffer_free(data, len);
            pdfalma_document_close(document);
        }
    }

    #[test]
    fn document_write_with_null_arguments_returns_invalid_argument() {
        // Arrange
        let bytes = minimal_pdf();
        let mut document: *mut super::pdfalma_document = std::ptr::null_mut();
        let opened = unsafe { pdfalma_document_open(bytes.as_ptr(), bytes.len(), &mut document) };
        let mut data: *mut u8 = std::ptr::NonNull::<u8>::dangling().as_ptr();
        let mut len = 7_usize;

        // Act
        let null_out_data =
            unsafe { pdfalma_document_write(document, std::ptr::null_mut(), &mut len) };
        let null_out_len =
            unsafe { pdfalma_document_write(document, &mut data, std::ptr::null_mut()) };
        let null_document =
            unsafe { pdfalma_document_write(std::ptr::null(), &mut data, &mut len) };

        // Assert
        assert_eq!(opened, Status::Ok);
        assert_eq!(null_out_data, Status::InvalidArgument);
        assert_eq!(null_out_len, Status::InvalidArgument);
        assert_eq!(null_document, Status::InvalidArgument);
        assert!(data.is_null());
        assert_eq!(len, 0);
        assert_eq!(unsafe { pdfalma_document_close(document) }, Status::Ok);
    }

    #[test]
    fn buffer_free_with_null_pointer_is_noop() {
        // Arrange
        pdfalma_clear_error();

        // Act
        unsafe { pdfalma_buffer_free(std::ptr::null_mut(), 42) };

        // Assert
        assert!(pdfalma_last_error().is_null());
    }
}
