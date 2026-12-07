/* atomic.h: the atomic=N cost kind and the memory-order facts, in one module. */
#ifndef ATOMIC_H
#define ATOMIC_H

#include <pthread.h>

#include "carat.h"

typedef struct {
  uint32_t _v;
} atomic_ctr;

/* One acquire load: within atomic=1. */
uint32_t atomic_load(const atomic_ctr *c) CARAT_OBSERVER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=1") CARAT_CONCURRENCY("atomic");

/* One release store: within atomic=1. */
void atomic_one(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=1") CARAT_CONCURRENCY("atomic");

/* Two atomic ops against atomic=1: over the ceiling. */
void atomic_over(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=1") CARAT_CONCURRENCY("atomic");

/* One atomic op against atomic=3: slack. */
void atomic_slack(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=3") CARAT_CONCURRENCY("atomic");

/* Success and failure orderings differ: the one place failure_ordering lives. */
bool atomic_cas(atomic_ctr *c, uint32_t want, uint32_t next) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=1") CARAT_CONCURRENCY("atomic");

/* A sequential callee: no atomics reachable, so no atomic= is needed. */
void atomic_seq_callee(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

/* An atomic callee with no atomic= ceiling: unbounded by its own choice. */
void atomic_hot_callee(atomic_ctr *c, uint32_t v) CARAT_TOTAL CARAT_CONCURRENCY("atomic");

/* atomic=0 survives a call into a sequential datum (a peer module, so the
 * datum decides the cost rather than an inline measurement) ... */
void atomic_calls_seq(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=0") CARAT_CONCURRENCY("sequential");

/* ... and does not survive a call into an atomic datum with no ceiling. */
void atomic_calls_hot(atomic_ctr *c, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=0") CARAT_CONCURRENCY("atomic");

/* Blocking: sync, never atomic. */
void atomic_mutex_take(pthread_mutex_t *mu) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=0") CARAT_CONCURRENCY("shared");

#endif
