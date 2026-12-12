#include <stdio.h>
#include <string.h>

#include "pdfalma.h"

static int failures = 0;

static void expect_status(const char *label, pdfalma_status actual, pdfalma_status expected)
{
    if (actual == expected) {
        printf("ok   %-24s status=%d\n", label, (int)actual);
        return;
    }

    printf("FAIL %-24s atteso=%d ottenuto=%d\n", label, (int)expected, (int)actual);
    failures++;
}

static void expect_true(const char *label, int condition)
{
    if (condition) {
        printf("ok   %-24s\n", label);
        return;
    }

    printf("FAIL %-24s\n", label);
    failures++;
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

    pdfalma_clear_error();
    expect_true("last_error azzerato", pdfalma_last_error() == NULL);

    if (failures != 0) {
        printf("\n%d verifiche fallite\n", failures);
        return 1;
    }

    printf("\nsmoke C: ok\n");
    return 0;
}
