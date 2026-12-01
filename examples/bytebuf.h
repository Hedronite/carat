/* bytebuf.h: DATUM. An owning, growable byte buffer (C-POIRE CC-05, CC-07, CC-08).
 * Owner: whoever holds a bytebuf frees it with bytebuf_free. */
#ifndef BYTEBUF_H
#define BYTEBUF_H

#include "carat.h"
#include "str8.h"

#include <string.h>

typedef struct {
  uint8_t *_data;
  size_t _len;
  size_t _cap;
} bytebuf;

typedef enum { BYTEBUF_OK = 0, BYTEBUF_OVERFLOW, BYTEBUF_NO_MEMORY } bytebuf_error;

void bytebuf_free(bytebuf *b) CARAT_CONCURRENCY("sequential");
/* Room for `additional` more bytes; on failure the buffer is unchanged. */
[[nodiscard]] bytebuf_error bytebuf_reserve(bytebuf *b, size_t additional)
    CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;
[[nodiscard]] bytebuf_error bytebuf_append(bytebuf *b, str8 s) CARAT_CONCURRENCY("sequential");
/* Joins parts into *out. *out is written only on success (ownership moves then). */
[[nodiscard]] bytebuf_error bytebuf_join(bytebuf *out, const str8 *parts, size_t n, str8 sep)
    CARAT_CONCURRENCY("sequential");
str8 bytebuf_view(const bytebuf *b) CARAT_OBSERVER CARAT_TOTAL;

/* Every state a caller can build: an empty buffer with some bytes appended. */
static inline void bytebuf_generate(bytebuf *b, const uint8_t *bytes, size_t n) CARAT_GENERATOR {
  *b = (bytebuf){0};
  (void)bytebuf_append(b, (str8){.data = bytes, .len = n});
}

/* Appending adds exactly the bytes of s after the bytes already held
 * (when allocation succeeds; on failure the buffer is unchanged). */
static inline bool law_bytebuf_append_concat(const uint8_t *a, size_t na, str8 s)
    CARAT_LAW("proposed") {
  bytebuf b = {0};
  bool ok = bytebuf_append(&b, (str8){.data = a, .len = na}) == BYTEBUF_OK &&
            bytebuf_append(&b, s) == BYTEBUF_OK;
  str8 v = bytebuf_view(&b);
  bool same = !ok || (v.len == na + s.len && (na == 0 || memcmp(v.data, a, na) == 0) &&
                      (s.len == 0 || memcmp(v.data + na, s.data, s.len) == 0));
  bytebuf_free(&b);
  return same;
}

#endif
