/* histo.c: HABIT. */
#include "histo.h"

#include "carat_task.h"

typedef struct {
  const uint8_t *data;
  size_t n;
  uint64_t partial[HISTO_CHUNKS][256];
} job;

static void count_chunk(size_t k, void *ctx) {
  job *j = ctx;
  size_t per = j->n / HISTO_CHUNKS;
  size_t lo = k * per;
  size_t hi = k + 1 == HISTO_CHUNKS ? j->n : lo + per;
  for (size_t i = lo; i < hi; i++) j->partial[k][j->data[i]] += 1;
}

void histo_bytes(const uint8_t *data, size_t n, uint64_t out[256]) {
  job j = {.data = data, .n = n}; /* 16 KiB on the stack; owned by this call */
  carat_par_for(HISTO_CHUNKS, count_chunk, &j);
  for (size_t b = 0; b < 256; b++) {
    uint64_t sum = 0;
    for (size_t k = 0; k < HISTO_CHUNKS; k++) sum += j.partial[k][b];
    out[b] = sum;
  }
}

uint64_t histo_digest(const uint64_t h[256]) {
  uint64_t d = UINT64_C(14695981039346656037);
  for (size_t b = 0; b < 256; b++) {
    uint64_t v = h[b];
    for (int i = 0; i < 8; i++) {
      d ^= (v >> (8 * i)) & 0xFFu;                        /* truncation spelled as a mask */
      d = carat_wrap_mul_u64(d, UINT64_C(1099511628211)); /* FNV wraps by design: said so */
    }
  }
  return d;
}
