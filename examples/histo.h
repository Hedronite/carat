/* histo.h: DATUM. A `parallel`-tier function that also runs in the pure modus. */
#ifndef HISTO_H
#define HISTO_H

#include "carat.h"

enum { HISTO_CHUNKS = 8 };

/* Byte histogram of data[0..n), computed as HISTO_CHUNKS fork-join strips
 * whose partial counts are summed in chunk order. Deterministic: the result
 * does not depend on scheduling, so the pure modus (one thread, wasm32, no
 * imports) and the native modus (threads) must agree bit for bit. */
void histo_bytes(const uint8_t *data, size_t n, uint64_t out[256]) CARAT_CONCURRENCY("parallel")
    CARAT_USES("") CARAT_COST("copy=0,sync=0");

/* A digest of a histogram, for comparing two runs. FNV-1a over the counts. */
uint64_t histo_digest(const uint64_t h[256]) CARAT_CONCURRENCY("sequential") CARAT_TOTAL;

/* Digest is sensitive to the last byte of the last bucket (rules out loop-skip stubs). */
static inline bool law_histo_digest_sensitive(void) CARAT_LAW("proposed") {
  uint64_t z[256] = {0};
  uint64_t a[256] = {0};
  a[255] = UINT64_C(1) << 56;
  uint64_t dz = histo_digest(z);
  return dz != UINT64_C(14695981039346656037) && histo_digest(a) != dz;
}

#endif
