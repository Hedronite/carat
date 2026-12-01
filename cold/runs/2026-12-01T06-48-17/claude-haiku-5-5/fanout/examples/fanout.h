/* fanout.h: checksum buffers concurrently (datum). */
#ifndef FANOUT_H
#define FANOUT_H

#include "carat.h"

/* FNV-1a 64 per buffer, wrapping sum of the n hashes; 0 when n is 0.
 * Each buffer is hashed by its own task. The result does not depend on
 * scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CARAT_CONCURRENCY("tasks") CARAT_USES("");

#endif /* FANOUT_H */
