#include "sumsq.h"

#include "calx_task.h"

typedef struct {
  const uint32_t *xs;
  size_t n;
  size_t chunk;
  uint64_t partial[SUMSQ_CHUNKS];
} chunk_ctx;

static size_t min_size(size_t a, size_t b) { return a < b ? a : b; }

/* Chunk i covers [lo, hi) with lo = min(i*chunk, n), hi = min(lo+chunk, n).
 * i < 8 and chunk <= (2^20 + 7)/8, so i*chunk and lo+chunk cannot overflow;
 * lo <= hi <= n, so the loop never reads past xs[n-1]. */
static void sum_chunk(size_t i, void *ctx) {
  chunk_ctx *c = (chunk_ctx *)ctx;
  size_t lo = min_size(i * c->chunk, c->n);
  size_t hi = min_size(lo + c->chunk, c->n);
  uint64_t acc = 0;
  for (size_t j = lo; j < hi; j++) {
    uint64_t v = c->xs[j]; /* < 65536 */
    acc += v * v;          /* square < 2^32; running sum < 2^52 */
  }
  c->partial[i] = acc; /* the only slot index i writes */
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  if (n == 0) return 0;

  chunk_ctx c = {
      .xs = xs,
      .n = n,
      .chunk = (n + (SUMSQ_CHUNKS - 1u)) / SUMSQ_CHUNKS,
      .partial = {0},
  };

  calx_par_for(SUMSQ_CHUNKS, sum_chunk, &c);

  /* Combine in fixed index order: deterministic regardless of scheduling. */
  uint64_t total = 0;
  for (size_t i = 0; i < SUMSQ_CHUNKS; i++) total += c.partial[i];
  return total;
}
