/* fanout.h: the datum. Checksum buffers concurrently. */
#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* FNV-1a 64 of each of the n buffers (n <= 16), one task per buffer in a
 * scope with at most 3 running at once. Returns the wrapping sum of the n
 * hashes, or 0 when n is 0. The result does not depend on scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
