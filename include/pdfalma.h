/*
 * PdfAlma C ABI — contratto unico verso tutti i client.
 * Dichiarazioni allineate a crates/pdf-ffi; dettagli in README.md.
 */
#ifndef PDFALMA_H
#define PDFALMA_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define PDFALMA_VERSION_MAJOR 0
#define PDFALMA_VERSION_MINOR 2
#define PDFALMA_VERSION_PATCH 0

/* Valori stabili: parte del contratto ABI. */
typedef enum pdfalma_status {
    PDFALMA_OK = 0,
    PDFALMA_INVALID_ARGUMENT = 1,
    PDFALMA_TRUNCATED = 2,
    PDFALMA_INVALID_HEADER = 3,
    PDFALMA_UNSUPPORTED = 4,
    PDFALMA_INTERNAL_ERROR = 5,
    PDFALMA_PARSE_ERROR = 6
} pdfalma_status;

/* Handle opaco a un documento aperto; nessun campo è ispezionabile. */
typedef struct pdfalma_document pdfalma_document;

/* Stringa statica terminata da NUL, mai NULL, valida per tutto il processo. */
const char *pdfalma_version(void);

/* Messaggio dell'ultimo errore del thread corrente, o NULL se assente.
 * In caso di panico interno restituisce una stringa statica di errore. */
const char *pdfalma_last_error(void);

/* Azzera il messaggio del thread corrente; no-op se lo stato non è scrivibile. */
void pdfalma_clear_error(void);

/* Valida solo il magic number %PDF-x.y; nessun oggetto PDF viene interpretato. */
pdfalma_status pdfalma_check_header(const uint8_t *data, size_t len);

/* Apre un documento: in errore *out_document resta NULL e last_error è popolato. */
pdfalma_status pdfalma_document_open(const uint8_t *data, size_t len,
                                     pdfalma_document **out_document);

/* Scrive il numero di oggetti indiretti del documento. */
pdfalma_status pdfalma_document_object_count(const pdfalma_document *document,
                                             uint64_t *out_count);

/* Riscrive il documento in un PDF autonomo (xref classica). Il buffer scritto
 * va liberato con pdfalma_buffer_free passando lo stesso *out_len; in errore
 * entrambi gli out-param sono azzerati. Resta valido dopo document_close. */
pdfalma_status pdfalma_document_write(const pdfalma_document *document,
                                      uint8_t **out_data, size_t *out_len);

/* Libera un buffer di pdfalma_document_write: len deve essere quello restituito.
 * Non usare free() della libc; NULL è un no-op. */
void pdfalma_buffer_free(uint8_t *data, size_t len);

/* Chiude e libera l'handle; NULL è un no-op riuscito, l'handle non è più valido. */
pdfalma_status pdfalma_document_close(pdfalma_document *document);

#ifdef __cplusplus
}
#endif

#endif /* PDFALMA_H */
