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
#define PDFALMA_VERSION_MINOR 1
#define PDFALMA_VERSION_PATCH 0

/* Valori stabili: parte del contratto ABI. */
typedef enum pdfalma_status {
    PDFALMA_OK = 0,
    PDFALMA_INVALID_ARGUMENT = 1,
    PDFALMA_TRUNCATED = 2,
    PDFALMA_INVALID_HEADER = 3,
    PDFALMA_UNSUPPORTED = 4,
    PDFALMA_INTERNAL_ERROR = 5
} pdfalma_status;

/* Stringa statica terminata da NUL, mai NULL, valida per tutto il processo. */
const char *pdfalma_version(void);

/* Messaggio dell'ultimo errore del thread corrente, o NULL se assente.
 * In caso di panico interno restituisce una stringa statica di errore. */
const char *pdfalma_last_error(void);

/* Azzera il messaggio del thread corrente; no-op se lo stato non è scrivibile. */
void pdfalma_clear_error(void);

/* Valida solo il magic number %PDF-x.y; nessun oggetto PDF viene interpretato. */
pdfalma_status pdfalma_check_header(const uint8_t *data, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* PDFALMA_H */
