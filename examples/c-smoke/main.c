#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "pdfalma.h"

static int failures = 0;

static void expect_status(const char *label, pdfalma_status actual, pdfalma_status expected)
{
    if (actual == expected) {
        printf("ok   %-26s status=%d\n", label, (int)actual);
        return;
    }

    printf("FAIL %-26s atteso=%d ottenuto=%d\n", label, (int)expected, (int)actual);
    failures++;
}

static void expect_true(const char *label, int condition)
{
    if (condition) {
        printf("ok   %-26s\n", label);
        return;
    }

    printf("FAIL %-26s\n", label);
    failures++;
}

static int append(char *buffer, size_t capacity, size_t *position, const char *text)
{
    size_t length = strlen(text);
    if (*position + length + 1 > capacity) {
        return 0;
    }

    memcpy(buffer + *position, text, length);
    *position += length;
    buffer[*position] = '\0';
    return 1;
}

static int append_format(char *buffer, size_t capacity, size_t *position, const char *format, ...)
{
    va_list arguments;
    va_start(arguments, format);
    int written = vsnprintf(buffer + *position, capacity - *position, format, arguments);
    va_end(arguments);

    if (written < 0 || (size_t)written >= capacity - *position) {
        return 0;
    }

    *position += (size_t)written;
    return 1;
}

/* Costruisce in memoria un PDF con catalog, pages, page e content stream. */
static int build_pdf(char *buffer, size_t capacity, size_t *object_count)
{
    static const char *const bodies[] = {
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>",
    };
    static const char content[] = "BT /F1 12 Tf (Ciao) Tj ET";
    size_t offsets[4];
    size_t position = 0;

    if (!append(buffer, capacity, &position, "%PDF-1.4\n")) {
        return 0;
    }

    for (size_t index = 0; index < 3; index++) {
        offsets[index] = position;
        if (!append_format(buffer, capacity, &position, "%zu 0 obj\n%s\nendobj\n",
                           index + 1, bodies[index])) {
            return 0;
        }
    }

    offsets[3] = position;
    if (!append_format(buffer, capacity, &position,
                       "4 0 obj\n<< /Length %zu >>\nstream\n%s\nendstream\nendobj\n",
                       strlen(content), content)) {
        return 0;
    }

    size_t xref = position;
    if (!append(buffer, capacity, &position, "xref\n0 5\n0000000000 65535 f \n")) {
        return 0;
    }
    for (size_t index = 0; index < 4; index++) {
        if (!append_format(buffer, capacity, &position, "%010zu 00000 n \n", offsets[index])) {
            return 0;
        }
    }
    if (!append_format(buffer, capacity, &position,
                       "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n%zu\n%%%%EOF\n", xref)) {
        return 0;
    }

    *object_count = 4;
    return 1;
}

int main(void)
{
    const char *version = pdfalma_version();
    if (version == NULL || version[0] == '\0') {
        printf("FAIL pdfalma_version ha restituito una stringa vuota\n");
        return 1;
    }

    printf("pdfalma %s\n", version);

    const char *valid = "%PDF-1.7\n";
    pdfalma_clear_error();
    expect_status("header valido",
                  pdfalma_check_header((const uint8_t *)valid, strlen(valid)),
                  PDFALMA_OK);
    expect_true("nessun errore dopo ok", pdfalma_last_error() == NULL);

    const char *truncated = "%PDF-";
    expect_status("header troncato",
                  pdfalma_check_header((const uint8_t *)truncated, strlen(truncated)),
                  PDFALMA_TRUNCATED);

    const char *broken = "not a pdf";
    pdfalma_clear_error();
    expect_status("header non valido",
                  pdfalma_check_header((const uint8_t *)broken, strlen(broken)),
                  PDFALMA_INVALID_HEADER);

    const char *message = pdfalma_last_error();
    expect_true("last_error popolato", message != NULL);
    if (message != NULL) {
        printf("     last_error: %s\n", message);
    }

    expect_status("puntatore nullo", pdfalma_check_header(NULL, 0), PDFALMA_INVALID_ARGUMENT);

    char pdf[4096];
    size_t expected_objects = 0;
    pdfalma_document *document = NULL;

    expect_true("fixture costruita", build_pdf(pdf, sizeof pdf, &expected_objects));

    pdfalma_clear_error();
    expect_status("document open",
                  pdfalma_document_open((const uint8_t *)pdf, strlen(pdf), &document),
                  PDFALMA_OK);
    expect_true("handle non nullo", document != NULL);

    uint64_t objects = 0;
    expect_status("document object count",
                  pdfalma_document_object_count(document, &objects),
                  PDFALMA_OK);
    expect_true("conteggio oggetti", objects == (uint64_t)expected_objects);

    expect_status("object count senza out",
                  pdfalma_document_object_count(document, NULL),
                  PDFALMA_INVALID_ARGUMENT);
    expect_status("object count handle nullo",
                  pdfalma_document_object_count(NULL, &objects),
                  PDFALMA_INVALID_ARGUMENT);

    uint8_t *written = NULL;
    size_t written_len = 0;
    expect_status("document write",
                  pdfalma_document_write(document, &written, &written_len),
                  PDFALMA_OK);
    expect_true("buffer scritto", written != NULL && written_len > 0);

    pdfalma_document *rewritten = NULL;
    expect_status("open buffer scritto",
                  pdfalma_document_open(written, written_len, &rewritten),
                  PDFALMA_OK);
    uint64_t rewritten_objects = 0;
    expect_status("object count scritto",
                  pdfalma_document_object_count(rewritten, &rewritten_objects),
                  PDFALMA_OK);
    expect_true("conteggio preservato", rewritten_objects == objects);
    expect_status("close buffer scritto", pdfalma_document_close(rewritten), PDFALMA_OK);

    pdfalma_buffer_free(written, written_len);
    written = NULL;
    written_len = 0;
    expect_status("write handle nullo", pdfalma_document_write(NULL, &written, &written_len),
                  PDFALMA_INVALID_ARGUMENT);
    pdfalma_buffer_free(NULL, 0);

    expect_status("document close", pdfalma_document_close(document), PDFALMA_OK);
    expect_status("document close NULL", pdfalma_document_close(NULL), PDFALMA_OK);

    pdfalma_document *rejected = NULL;
    pdfalma_clear_error();
    expect_status("open input non PDF",
                  pdfalma_document_open((const uint8_t *)broken, strlen(broken), &rejected),
                  PDFALMA_PARSE_ERROR);
    expect_true("handle nullo dopo errore", rejected == NULL);
    expect_true("last_error dopo parse", pdfalma_last_error() != NULL);

    pdfalma_clear_error();
    expect_status("open dati nulli", pdfalma_document_open(NULL, 0, &rejected),
                  PDFALMA_INVALID_ARGUMENT);

    pdfalma_clear_error();
    expect_true("last_error azzerato", pdfalma_last_error() == NULL);

    if (failures != 0) {
        printf("\n%d verifiche fallite\n", failures);
        return 1;
    }

    printf("\nsmoke C: ok\n");
    return 0;
}
