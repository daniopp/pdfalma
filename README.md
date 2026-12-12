# PdfAlma

**Stato: Fase 2 — parser + writer.** Il core legge header, tabella xref classica (con
catena `/Prev`), trailer e oggetti indiretti, compresi gli stream senza filtro e con
`/FlateDecode`; riscrive inoltre un documento in un PDF autonomo con xref classica
(`Document::to_bytes`), rileggibile dal parser con oggetti uguali. Non c'è salvataggio
incrementale, rendering, editing né decifratura: un documento cifrato o un costrutto
fuori scope restituisce un errore tipizzato, mai un risultato inventato.
I limiti espliciti sono più sotto. Il README viene aggiornato fase per fase, senza
anticipare funzionalità che non esistono.

Progetto di studio, licenza `MIT OR Apache-2.0`, manutenuto da [daniopp](https://github.com/daniopp).

## Scopo

PdfAlma vuole diventare una libreria PDF in Rust puro con un **unico contratto binario
(C ABI) verso tutti i client**: server, desktop, web (WASM) e mobile. Il core resta
`no_std` + `alloc` e con una sola dipendenza pure-Rust (`miniz_oxide`, per
`/FlateDecode`), così lo stesso codice può girare su un backend, in un `staticlib`
linkato a un'app nativa, o compilato a WASM per il browser.

Il livello dichiarato è **studio**: l'obiettivo è capire il formato PDF implementandolo
da zero e documentando le scelte, non competere con i motori maturi elencati più sotto.

## Architettura

```
            ┌──────────────────────────────┐
            │  client: server, desktop,    │
            │  web (WASM), mobile           │
            └──────────────┬───────────────┘
                           │ C ABI stabile (include/pdfalma.h)
            ┌──────────────▼───────────────┐
            │  crates/pdf-ffi              │  std: TLS per last_error,
            │  staticlib + cdylib + rlib   │  catch_unwind al confine
            └──────────────┬───────────────┘
                           │ API Rust pura
            ┌──────────────▼───────────────┐
            │  crates/pdf-core             │  #![no_std] + alloc
            │  parsing, miniz_oxide        │  #![forbid(unsafe_code)]
            └──────────────────────────────┘
```

Regole di strato:

- **`pdf-core`** — logica PDF, `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`,
  errori tipizzati. L'unica dipendenza è `miniz_oxide` (`default-features = false`),
  puro Rust e compatibile `no_std`. Qui vive tutto ciò che è portabile.
- **`pdf-ffi`** — sottile, non prende decisioni di parsing: converte errori in codici
  C, gestisce il messaggio d'errore per thread e impedisce che un panico attraversi il
  confine C. È l'unico punto in cui serve `std`.
- I binding futuri (JNI, N-API, WASM, Swift/Kotlin) si generano **sopra la C ABI**,
  non duplicando logica.

### C ABI (Fase 2)

| Funzione | Contratto |
|---|---|
| `const char *pdfalma_version(void)` | Stringa statica `MAJOR.MINOR.PATCH` terminata da NUL. Mai `NULL`, valida per tutto il processo, anche se un panico interno viene intercettato. |
| `const char *pdfalma_last_error(void)` | Ultimo messaggio del **thread corrente**, o `NULL` se non c'è errore. Valido fino alla prossima chiamata che lo sostituisce o lo azzera **sullo stesso thread**. In caso di panico interno restituisce una stringa statica di errore: `NULL` significa sempre e solo "nessun errore". |
| `void pdfalma_clear_error(void)` | Azzera il messaggio del thread corrente; se lo stato non è scrivibile (panico interno intercettato) è un no-op e l'errore precedente resta invariato. |
| `pdfalma_status pdfalma_check_header(const uint8_t *data, size_t len)` | Valida il solo magic number `%PDF-x.y`. `data` non deve essere `NULL`; con `len == 0` risponde `PDFALMA_TRUNCATED`. |
| `pdfalma_status pdfalma_document_open(const uint8_t *data, size_t len, pdfalma_document **out_document)` | Parsa un documento e scrive l'handle opaco in `*out_document`. In errore `*out_document` resta `NULL`, lo stato è `PDFALMA_PARSE_ERROR` e `last_error` ha il dettaglio. |
| `pdfalma_status pdfalma_document_object_count(const pdfalma_document *document, uint64_t *out_count)` | Numero di oggetti indiretti in uso. Handle o out-param `NULL` → `PDFALMA_INVALID_ARGUMENT`. |
| `pdfalma_status pdfalma_document_write(const pdfalma_document *document, uint8_t **out_data, size_t *out_len)` | Riscrive il documento in un PDF autonomo (xref classica) e scrive in `*out_data`/`*out_len` un buffer posseduto dal chiamante. Il buffer resta valido anche dopo `close`; va liberato con `pdfalma_buffer_free`. Out-param o handle `NULL` → `PDFALMA_INVALID_ARGUMENT` con gli out-param azzerati. |
| `void pdfalma_buffer_free(uint8_t *data, size_t len)` | Libera il buffer di `pdfalma_document_write`; `len` deve essere quello restituito dalla `write`. Il buffer **non** va liberato con `free()` della libc. `NULL` è un no-op. |
| `pdfalma_status pdfalma_document_close(pdfalma_document *document)` | Libera l'handle; `NULL` è un no-op riuscito. Dopo la chiamata il puntatore non è più valido: **il double-close è un errore del chiamante**, documentato come tale. |

Note di contratto:

- I **codici di stato** (`pdfalma_status`) sono il contratto leggibile dalle macchine e
  non cambiano significato tra le versioni. I messaggi di `pdfalma_last_error` sono
  testi italiani pensati per un umano: **non vanno parsati**.
- **Ogni** entry point C intercetta i panici con `catch_unwind` e nessun panico attraversa
  il confine: le funzioni con stato dichiarato (`pdfalma_check_header`) rispondono
  `PDFALMA_INTERNAL_ERROR`, quelle che restituiscono stringhe mantengono il contratto con
  un valore statico di fallback, `pdfalma_clear_error` diventa un no-op.
- Le stringhe restituite sono "borrowed": chi chiama non deve liberarle, ma non deve
  nemmeno conservarne il puntatore oltre il tempo documentato.
- Il contenimento dei panici assume `panic = "unwind"` (default di Cargo): con
  `panic = "abort"` non esiste punto di cattura e il processo terminerebbe.
- Gli handle `pdfalma_document` sono "owned" dal chiamante: una sola `close` per ogni
  `open` riuscita. Il parser è eager: a `open` riuscita tutti gli oggetti sono già in
  memoria entro i limiti, quindi nessuna chiamata successiva alloca.
- Il buffer di `pdfalma_document_write` è indipendente dalla vita dell'handle: si libera
  con `pdfalma_buffer_free` e lo stesso `len` restituito, prima o dopo la `close`.

### Fase 2: cosa è supportato e cosa no

Supportato:

- header `%PDF-x.y`, `startxref`, tabella xref classica con sottosezioni, catena
  `/Prev` con limite di iterazioni e rilevamento di cicli;
- trailer fuso (`Root`, `Size`, `Prev`, `Encrypt` rilevato e rifiutato);
- oggetti indiretti con tipi `null`, booleani, interi, reali, nomi (con escape `#xx`),
  stringhe letterali ed esadecimali, array, dizionari (ordine preservato), riferimenti;
- stream con `/Length` intero **diretto**, dati grezzi e filtri: nessuno e
  `/FlateDecode` (zlib, `miniz_oxide` con limite di output anti-bomba);
- riscrittura completa (`Document::to_bytes`, esposta da `pdfalma_document_write`):
  output deterministico con xref classica, stream emessi con i byte grezzi originali e
  `/Length` ricalcolato, trailer senza `Prev`/`XRefStm`/`Encrypt` e `Size` ricalcolato.
  La riscrittura è dal modello: non preserva la formattazione dell'input.

**Non supportato in questa fase** (errore tipizzato, non interpretazione silenziosa):

- salvataggio incrementale (`/Prev` in output): è la Fase 2b;
- xref stream e object stream (PDF 1.5+);
- `/Length` indiretto;
- filtri diversi da `FlateDecode` (es. `LZWDecode`, `ASCIIHexDecode`, `DCTDecode`) e
  predictor PNG/TIFF in `/DecodeParms`;
- documenti cifrati (`/Encrypt` → `Error::Encrypted`);
- content stream, testo, font, rendering, editing e firme.

[`Limits`](crates/pdf-core/src/limits.rs) rende configurabili i limiti anti-bomba:
oggetti massimi, entry xref massime, dimensione massima di un oggetto e di uno stream
decodificato, profondità di annidamento e iterazioni `/Prev`. I default sono tarati su
documenti comuni; chi non si fida dell'input li abbassa.

## Struttura del repository

```
Cargo.toml                  workspace (resolver 2, edition 2021)
crates/pdf-core/            core no_std+alloc: oggetti, parser, writer, xref, filtri, limiti
crates/pdf-ffi/             C ABI (libpdfalma_ffi: staticlib, cdylib, rlib)
include/pdfalma.h           header C pubblico, da tenere allineato alla ABI
examples/c-smoke/main.c     consumer C minimale, usato anche dalla CI
.github/workflows/ci.yml    fmt, clippy, test, build release e smoke C
```

## Build e verifica

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release

gcc -std=c11 -Wall -Wextra -Werror -I include \
    examples/c-smoke/main.c target/release/libpdfalma_ffi.a \
    -lpthread -ldl -lm -o /tmp/pdfalma-c-smoke
/tmp/pdfalma-c-smoke
```

Output atteso dello smoke (estratto):

```
pdfalma 0.2.0
ok   header valido              status=0
ok   nessun errore dopo ok
ok   header troncato            status=2
ok   header non valido          status=3
ok   last_error popolato
     last_error: header non valido: atteso il prefisso %PDF-x.y
ok   puntatore nullo            status=1
ok   fixture costruita
ok   document open              status=0
ok   handle non nullo
ok   document object count      status=0
ok   conteggio oggetti
ok   object count senza out     status=1
ok   object count handle nullo  status=1
ok   document write             status=0
ok   buffer scritto
ok   open buffer scritto        status=0
ok   object count scritto       status=0
ok   conteggio preservato
ok   close buffer scritto       status=0
ok   write handle nullo         status=1
ok   document close             status=0
ok   document close NULL        status=0
ok   open input non PDF         status=6
ok   handle nullo dopo errore
ok   last_error dopo parse
ok   open dati nulli            status=1
ok   last_error azzerato

smoke C: ok
```

## Roadmap

| Fase | Contenuto | Stato |
|---|---|---|
| 0 | Scaffold: core no_std, C ABI, header C, CI, smoke C | **completata** |
| 1 | Parser: lessico, oggetti, xref classica, trailer, stream FlateDecode | **completata** |
| 2 | Writer: riscrittura completa del modello, xref classica in output, C ABI `write` | **completata** |
| 2b | Salvataggio incrementale: append con `/Prev`, aggiornamento senza riscrittura | pianificata |
| 3 | Content stream e testo: operatori, estrazione testo, encoding | pianificata |
| 4 | Rendering: rasterizzazione via [hayro](https://github.com/LaurenzV/hayro) | pianificata |
| 5 | Editing e form: annotazioni, AcroForm, merge/split | pianificata |
| 6 | Crypto e firme: AES/RC4, firme digitali | pianificata |
| 7 | Binding: WASM, JVM, Node, iOS/Android sopra la C ABI | pianificata |

## Riferimenti e regola clean-room

PdfAlma è **clean-room**: dai progetti elencati si studiano *concetti, architetture e
scelte di formato*, mai il codice. Nessuna riga viene copiata, tradotta o adattata —
in particolare da progetti AGPL/GPL (MuPDF, Poppler, iText), la cui licenza
contaminerebbe questo repository. La specifica di riferimento è ISO 32000 e la
documentazione pubblica del formato.

| Progetto | Licenza | Cosa si studia (solo concetti) |
|---|---|---|
| [MuPDF](https://mupdf.com/) | AGPL-3.0 | Architettura documento/pagina, ciclo di interpretazione dei content stream, priorità fra velocità e fedeltà. |
| [PDFium](https://pdfium.googlesource.com/pdfium/) | BSD-3-Clause | Separazione netta fra parser e rendering, difese contro file ostili, API C come confine stabile. |
| [Poppler](https://poppler.freedesktop.org/) | GPL-2.0/3.0 | Modello documentale, recupero di xref danneggiate, gestione font e testo per pagina. |
| [pdf.js](https://github.com/mozilla/pdf.js) | Apache-2.0 | Parsing incrementale e con memoria limitata, gestione asincrona, rendering su canvas. |
| [QPDF](https://github.com/qpdf/qpdf) | Apache-2.0 | Normalizzazione e riscrittura della struttura, gestione conservativa di stream e xref, validazione. |
| [pypdf](https://github.com/py-pdf/pypdf) | BSD-3-Clause | API documentale ad alto livello, merge/split, gestione form e allegati. |
| [pikepdf](https://github.com/pikepdf/pikepdf) | MPL-2.0 | Binding di alto livello su un motore C++, object model condiviso fra linguaggi. |
| [PDFBox](https://pdfbox.apache.org/) | Apache-2.0 | Completezza dell'API, gestione font, crittografia, casi limite dei form. |
| [iText](https://itextpdf.com/) | AGPL-3.0 / commerciale | Modello di layout e composizione, firme digitali, gestione documentale enterprise. |
| [pdfcpu](https://github.com/pdfcpu/pdfcpu) | Apache-2.0 | Validazione e profili di conformità, modello "CLI first" con API interna riusabile. |
| [lopdf](https://github.com/J-F-Liu/lopdf) | MIT | Modello dati idiomatico in Rust per oggetti e documenti PDF. |
| [krilla](https://github.com/typst/krilla) | Apache-2.0 | Generazione di PDF in Rust: struttura di writer, font subsetting, output validato. |
| [hayro](https://github.com/LaurenzV/hayro) | Apache-2.0 | Rendering PDF in Rust puro, API minimale, uso di font e immagini senza C. |
| [PdfCraft](https://github.com/PdfCraft/PdfCraft) | MIT OR Apache-2.0 | Organizzazione di un editor PDF recente in Rust: workspace multi-crate, separazione UI/core. |

La tabella è un elenco di *idee da cui imparare*, non di dipendenze: PdfAlma non
linka né include codice di questi progetti.

## Licenza

Distribuito con doppia licenza, a scelta:

- [MIT](LICENSE-MIT)
- [Apache-2.0](LICENSE-APACHE-2.0)

Salvo dichiarazione contraria, ogni contributo è accettato con le stesse licenze.

Copyright 2026 daniopp.
