#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* Largest n that fanout_checksum accepts. */
#define FANOUT_MAX 16

/* Returns the wrapping sum of the FNV-1a 64 hash of each of the n buffers.
 * bufs[i] points to lens[i] bytes. Precondition: n <= FANOUT_MAX. For
 * n > FANOUT_MAX the function returns 0 and reads nothing. The result does
 * not depend on scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
