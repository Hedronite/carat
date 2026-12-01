#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* Wrapping sum of the FNV-1a 64 hashes of n buffers; 0 when n is 0.
 * Requires n <= 16 (traps otherwise). bufs[i] must hold lens[i] bytes. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
