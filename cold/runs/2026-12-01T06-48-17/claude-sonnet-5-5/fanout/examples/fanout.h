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
