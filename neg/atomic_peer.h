/* atomic_peer.h: a second module, so its datum decides the cost of a call. */
#ifndef ATOMIC_PEER_H
#define ATOMIC_PEER_H

#include "atomic.h"

/* Reachable atomics, but the datum declares no atomic= ceiling: unbounded. */
void atomic_peer_hot(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("atomic");

/* No atomics: the datum's tier implies atomic=0. */
void atomic_peer_seq(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

#endif
