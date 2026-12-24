/* bytebuf.c: HABIT. */
#include "bytebuf.h"

#include <stdckdint.h>
#include <stdlib.h>
#include <string.h>

/* Capacity constant, shrinkable under spec builds via -DCARAT_SPEC_SMALL_CAP=N.
 * Default is byte-identical to the original 64. */
#ifndef CARAT_SPEC_SMALL_CAP
#define CARAT_SPEC_SMALL_CAP 64
#endif

void bytebuf_free(bytebuf *b) {
  free(b->_data);
  *b = (bytebuf){0};
}

bytebuf_error bytebuf_reserve(bytebuf *b, size_t additional) {
  size_t needed = 0;
  if (ckd_add(&needed, b->_len, additional)) return BYTEBUF_OVERFLOW;
  if (needed <= b->_cap) return BYTEBUF_OK;
  size_t cap = b->_cap ? b->_cap : CARAT_SPEC_SMALL_CAP;
  while (cap < needed)
    if (ckd_mul(&cap, cap, (size_t)2)) cap = needed;
  void *tmp = realloc(b->_data, cap); /* never p = realloc(p, n): C-POIRE CC-05 */
  if (!tmp) return BYTEBUF_NO_MEMORY;
  b->_data = tmp;
  b->_cap = cap;
  return BYTEBUF_OK;
}

bytebuf_error bytebuf_append(bytebuf *b, str8 s) {
  if (s.len == 0) return BYTEBUF_OK;
  bytebuf_error e = bytebuf_reserve(b, s.len);
  if (e != BYTEBUF_OK) return e;
  memcpy(b->_data + b->_len, s.data, s.len);
  b->_len += s.len;
  return BYTEBUF_OK;
}

/* Single-exit cleanup (C-POIRE CC-07): scratch is freed on every path, and
 * ownership moves to *out only after every step succeeded. */
bytebuf_error bytebuf_join(bytebuf *out, const str8 *parts, size_t n, str8 sep) {
  bytebuf_error e = BYTEBUF_OK;
  bytebuf scratch = {0};
  for (size_t i = 0; i < n; i++) {
    if (i > 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;
    if ((e = bytebuf_append(&scratch, parts[i])) != BYTEBUF_OK) goto cleanup;
  }
  bytebuf_free(out);
  *out = scratch;
  scratch = (bytebuf){0};
cleanup:
  bytebuf_free(&scratch);
  return e;
}

str8 bytebuf_view(const bytebuf *b) { return (str8){.data = b->_data, .len = b->_len}; }
