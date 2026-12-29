/* EXI 2 from C: messages over one connection. The arguments are client.exig and
 * receipts.exig of fixtures/exi2-stream. */
#include "exi2.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

#define S(s) ((exi_str){(s), sizeof(s) - 1})
#define CLIENT S("jabber:client")
#define RECEIPTS S("urn:xmpp:receipts")

struct wire {
    uint8_t data[1024];
    size_t len;
};

static exi_status send_octets(void *user, const uint8_t *data, size_t len) {
    struct wire *w = user;
    if (len > sizeof w->data - w->len) return EXI_E_IO;
    memcpy(w->data + w->len, data, len);
    w->len += len;
    return EXI_OK;
}

static exi2_grammar *load(const char *path) {
    uint8_t data[1024];
    FILE *f = fopen(path, "rb");
    assert(f);
    size_t len = fread(data, 1, sizeof data, f);
    fclose(f);
    exi2_grammar *g;
    assert(exi2_grammar_new(data, len, &g) == EXI_OK);
    return g;
}

static void message(exi_writer *w, const exi2_document_config *cfg) {
    assert(exi2_writer_start_document(w, cfg) == EXI_OK);
    assert(exi_writer_start_element(w, CLIENT, S("message")) == EXI_OK);
    assert(exi_writer_attribute(w, S(""), S("id"), S("m1")) == EXI_OK);
    assert(exi_writer_start_element(w, RECEIPTS, S("request")) == EXI_OK);
    assert(exi_writer_end_element(w) == EXI_OK);
    assert(exi_writer_end_element(w) == EXI_OK);
    assert(exi_writer_end_document(w) == EXI_OK);
}

int main(int argc, char **argv) {
    assert(argc == 3);
    exi2_grammar *client = load(argv[1]), *receipts = load(argv[2]);

    struct wire wire = {.len = 0};
    const exi2_writer_config wc = {
        .size = sizeof wc, .write = send_octets, .write_user = &wire};
    exi_writer *w = exi2_writer_new(&wc);
    assert(w);
    uint32_t n, m;
    assert(exi2_writer_grammar(w, client, EXI2_BY_DIGEST, &n) == EXI_OK && n == 1);
    assert(exi2_writer_grammar(w, receipts, 0, &m) == EXI_OK && m == 2);

    exi_options options;
    exi_options_init(&options);
    options.flags = EXI_OPT_STRICT;
    exi2_document_config doc = {.size = sizeof doc, .grammar = n, .options = &options};
    size_t start = wire.len;
    message(w, &doc);
    size_t plain = wire.len - start;
    const exi2_embed embed = {RECEIPTS, S("request"), m, 0};
    doc.embed = &embed;
    doc.embed_count = 1;
    message(w, &doc);
    assert(wire.len - start - plain < plain);
    assert(exi2_writer_padding(w) == EXI_OK);

    /* A strict grammar refuses this attribute: the document is taken back. */
    size_t before = wire.len;
    assert(exi2_writer_start_document(w, &doc) == EXI_OK);
    assert(exi_writer_start_element(w, CLIENT, S("message")) == EXI_OK);
    assert(exi_writer_attribute(w, S(""), S("other"), S("x")) == EXI_E_UNENCODABLE);
    assert(exi2_writer_cancel_document(w) == EXI_OK);
    assert(wire.len == before);
    message(w, NULL);
    exi_writer_free(w);

    /* One octet at a time. */
    const exi2_grammar *known[] = {client};
    exi2_reader_config rc = {.size = sizeof rc, .grammars = known, .grammar_count = 1};
    exi_reader *r = exi2_reader_new(&rc);
    rc.grammar_count = 0;
    rc.flags = EXI2_RD_SKIP_MISSING;
    exi_reader *without = exi2_reader_new(&rc);
    assert(r && without);
    exi2_grammar_free(client);
    exi2_grammar_free(receipts);
    uint32_t documents = 0, requests = 0, skipped = 0, number, xml_1_1;
    exi_event ev;
    exi_status s;
    for (size_t i = 0; i < wire.len; ++i) {
        uint32_t last = i + 1 == wire.len ? EXI_FEED_FINAL : 0;
        assert(exi_reader_feed(r, wire.data + i, 1, last, NULL) == EXI_OK);
        assert(exi_reader_feed(without, wire.data + i, 1, last, NULL) == EXI_OK);
        while ((s = exi_reader_next(r, &ev)) == EXI_OK) {
            if (ev.type == EXI_EV_SD) {
                assert(exi2_reader_document(r, &number, &xml_1_1) == EXI_OK);
                assert(number == (documents < 2 ? 1 : 0) && !xml_1_1);
                ++documents;
            }
            requests += ev.type == EXI_EV_SE && !strcmp(ev.name.local.ptr, "request");
        }
        assert(s == (last ? EXI_END : EXI_NEED_INPUT));
        while ((s = exi_reader_next(without, &ev)) == EXI_OK) skipped += ev.type == EXI_EV_SD;
        assert(s == (last ? EXI_END : EXI_NEED_INPUT));
    }
    assert(documents == 3 && requests == 3 && skipped == 1);
    assert(exi_reader_reset(r) == EXI_E_STATE);
    exi_reader_free(r);
    exi_reader_free(without);

    /* A callback that fails stops the writer with its status. */
    wire.len = sizeof wire.data - 1;
    w = exi2_writer_new(&wc);
    assert(w);
    assert(exi2_writer_padding(w) == EXI_E_IO);
    assert(exi2_writer_start_document(w, NULL) == EXI_E_IO);
    exi_writer_free(w);
    assert(!exi2_writer_new(&wc));
}
