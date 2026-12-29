/* exi2.h: EXI 2 streams from C (preview, features "capi" and "exi2").
 *
 * EXI 2 is a draft, and so is this API: both change without a new ABI version. Use the
 * header that came with the library.
 *
 * exi2_reader_new and exi2_writer_new make an exi_reader and an exi_writer for the
 * functions of exi.h. A stream holds numbered grammars and any number of documents.
 *
 * Kept in step with src/capi/exi2.rs by hand; tests/c_api.rs checks every declaration,
 * value and layout against it.
 */
#ifndef EXI2_H
#define EXI2_H

#include "exi.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ----- grammars ----- */

/* An .exig file. Any number of readers and writers, on any threads, can use one. */
typedef struct exi2_grammar exi2_grammar;

EXI_API exi_status exi2_grammar_new(const uint8_t *data, size_t len, exi2_grammar **out);
/* Readers and writers keep what they need of it. */
EXI_API void exi2_grammar_free(exi2_grammar *g);

/* ----- reader ----- */

/* Skip documents that have a length and use a grammar the reader does not have. */
#define EXI2_RD_SKIP_MISSING (1 << 0)

typedef struct exi2_reader_config {
    uint32_t size;
    uint32_t flags;         /* EXI2_RD_* */
    const exi_limits *limits;
    const exi2_grammar *const *grammars; /* those the stream may name by digest */
    size_t grammar_count;
    uint64_t max_grammar_bytes; /* all grammars in the stream; 0: the default */
    uint32_t max_grammars;
    uint32_t _pad;
} exi2_reader_config;

/* exi_reader_next gives EXI_EV_SD to EXI_EV_ED for each document, and EXI_END after the
   last. exi_reader_reset does not work: make a new reader for each stream. */
EXI_API exi_reader *exi2_reader_new(const exi2_reader_config *cfg);
/* The grammar number of the current document, or of the last one, and whether it is
   XML 1.1. exi_reader_options has its options. EXI_E_STATE before the first one. */
EXI_API exi_status exi2_reader_document(exi_reader *r, uint32_t *grammar,
                                        uint32_t *xml_1_1);

/* ----- writer ----- */

typedef struct exi2_writer_config {
    uint32_t size;
    uint32_t _pad;
    exi_write_fn write;     /* NULL: accumulate, see exi_writer_take */
    void *write_user;
    const exi_limits *limits;
} exi2_writer_config;

/* Send the digest, not the grammar, to a peer known to have it. */
#define EXI2_BY_DIGEST (1 << 0)

#define EXI2_DOC_XML_1_1 (1 << 0)
/* Send the document as it is written, without its length. It cannot be cancelled. */
#define EXI2_DOC_STREAMED (1 << 1)

/* Elements of this name use another grammar of the stream, where a wildcard allows
   them. */
typedef struct exi2_embed {
    exi_str uri;
    exi_str local;
    uint32_t grammar;
    uint32_t _pad;
} exi2_embed;

typedef struct exi2_document_config {
    uint32_t size;
    uint32_t flags;         /* EXI2_DOC_* */
    uint32_t grammar;       /* from exi2_writer_grammar, or 0 for no schema */
    uint32_t _pad;
    const exi_options *options; /* NULL: the defaults. Without a schema id */
    const exi2_embed *embed;
    size_t embed_count;
} exi2_document_config;

EXI_API exi_writer *exi2_writer_new(const exi2_writer_config *cfg);
/* Adds a grammar, between documents. flags: 0 or EXI2_BY_DIGEST. */
EXI_API exi_status exi2_writer_grammar(exi_writer *w, const exi2_grammar *g,
                                       uint32_t flags, uint32_t *number);
/* One octet between documents: a keepalive. */
EXI_API exi_status exi2_writer_padding(exi_writer *w);
/* Then write as with exi.h, to exi_writer_end_document. NULL cfg: the defaults. */
EXI_API exi_status exi2_writer_start_document(exi_writer *w,
                                              const exi2_document_config *cfg);
/* Takes back the open document after any error in it. The writer goes on. */
EXI_API exi_status exi2_writer_cancel_document(exi_writer *w);

#ifdef __cplusplus
}
#endif

#endif /* EXI2_H */
