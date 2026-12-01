#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* Largest number of buffers accepted by one call. */
enum { FANOUT_MAX = 16 };

/* Wrapping sum of the FNV-1a 64 hashes of n buffers; 0 when n is 0.
 * Requires n <= FANOUT_MAX (traps otherwise). bufs[i] must point to
 * lens[i] readable bytes. The result does not depend on scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
