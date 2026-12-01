```c fanout.h
#ifndef FANOUT_H
#define FANOUT_H

#include "carat.h"

/* Largest number of buffers one call accepts.
 * An enum, not constexpr: the prover's C parser rejects constexpr. */
enum { FANOUT_MAX = 16 };

/* Wrapping sum of the FNV-1a 64 hashes of the n buffers; 0 when n is 0.
 * Requires n <= FANOUT_MAX; a larger n reads nothing and returns 0.
 * bufs[i] must point to lens[i] readable bytes and may be null when lens[i] is 0.
 * The buffers must not be modified during the call.
 *
 * PROOF GAP: the hash values and their sum are NOT proved. carat prove has no
 * body for carat_scope_open, carat_scope_spawn or carat_scope_close, so any law
 * that reaches a task is refuted for that reason. The one-byte and two-buffer
 * laws were therefore removed. Only the early-return cases are stated as laws.
 * Check the hashes, the sum and scheduling independence with runtime tests in
 * tests/fanout_test.c. Mutants in the task path may survive the laws. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CARAT_CONCURRENCY("tasks") CARAT_USES("");

static inline bool law_fanout_empty(void) CARAT_LAW("proposed") {
  const uint8_t *bufs[1] = {0};
  const size_t lens[1] = {0};
  return fanout_checksum(bufs, lens, 0) == 0;
}

static inline bool law_fanout_too_many(void) CARAT_LAW("proposed") {
  const uint8_t *bufs[1] = {0};
  const size_t lens[1] = {0};
  return fanout_checksum(bufs, lens, (size_t)FANOUT_MAX + 1u) == 0;
}

#endif /* FANOUT_H */
```
```c fanout.c
#include "fanout.h"

#include "carat_task.h"

enum { FANOUT_LIMIT = 3 };
static const uint64_t FANOUT_FNV_OFFSET = UINT64_C(14695981039346656037);
static const uint64_t FANOUT_FNV_PRIME = UINT64_C(1099511628211);

_Static_assert((int)FANOUT_MAX <= CARAT_SCOPE_MAX, "every buffer needs a child slot");

/* One job per buffer; each task writes only its own hash. */
typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash;
} fanout_job;

static void fanout_run(void *job) {
  fanout_job *j = job;
  uint64_t h = FANOUT_FNV_OFFSET;
  for (size_t i = 0; i < j->len; i++) {
    h ^= (uint64_t)j->buf[i];
    h = carat_wrap_mul_u64(h, FANOUT_FNV_PRIME);
  }
  j->hash = h;
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n == 0 || n > FANOUT_MAX) return 0;

  fanout_job jobs[FANOUT_MAX] = {0};
  carat_scope scope;
  carat_scope_open(&scope, FANOUT_LIMIT);
  for (size_t i = 0; i < n; i++) {
    jobs[i] = (fanout_job){.buf = bufs[i], .len = lens[i], .hash = 0};
    if (!carat_scope_spawn(&scope, fanout_run, &jobs[i])) fanout_run(&jobs[i]);
  }
  carat_scope_close(&scope);

  uint64_t sum = 0;
  for (size_t i = 0; i < n; i++) sum = carat_wrap_add_u64(sum, jobs[i].hash);
  return sum;
}
```
