#include "sumsq.h"

#include "carat_task.h"

enum { SUMSQ_CHUNKS = 8 };

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[SUMSQ_CHUNKS];
} sum_job;

/* Chunk i covers n / 8 elements; the first n % 8 chunks take one extra. */
static void sum_chunk(size_t i, void *ctx) {
  sum_job *job = (sum_job *)ctx;
  const size_t base = job->n / SUMSQ_CHUNKS;
  const size_t extra = job->n % SUMSQ_CHUNKS;
  const size_t begin = i * base + (i < extra ? i : extra);
  const size_t end = begin + base + (i < extra ? (size_t)1 : (size_t)0);

  uint64_t sum = 0;
  for (size_t k = begin; k < end; k++) {
    const uint64_t x = job->xs[k];
    sum += x * x;
  }
  job->partial[i] = sum;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  if (n == 0) {
    return 0;
  }

  sum_job job = {.xs = xs, .n = n, .partial = {0}};
  carat_par_for(SUMSQ_CHUNKS, sum_chunk, &job);

  uint64_t total = 0;
  for (size_t i = 0; i < SUMSQ_CHUNKS; i++) {
    total += job.partial[i];
  }
  return total;
}
