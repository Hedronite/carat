```c
/* fanout.h: checksum up to 16 buffers concurrently, one task per buffer. */
#ifndef FANOUT_H
#define FANOUT_H

#include "carat.h"

/* FNV-1a 64 parameters. */
static constexpr uint64_t fanout_fnv_offset = UINT64_C(14695981039346656037);
static constexpr uint64_t fanout_fnv_prime = UINT64_C(1099511628211);

/* Most children run at once inside the scope. */
static constexpr unsigned fanout_limit = 3u;
/* Most buffers handled by one scope. */
static constexpr size_t fanout_max_bufs = 16u;

/* FNV-1a 64 of p[0..n). A null p hashes as the empty buffer. */
uint64_t fanout_fnv1a64(const uint8_t *p, size_t n) CARAT_TOTAL CARAT_STACK_BOUNDED
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential") CARAT_USES("");

/* Wrapping sum of fanout_fnv1a64(bufs[i], lens[i]) for i in [0, n); 0 when n is 0.
 * Intended for n <= 16: one task per buffer in a carat_scope with at most 3 running
 * at once. Larger n is processed in batches of 16. The result does not depend on
 * scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CARAT_CONCURRENCY("tasks") CARAT_USES("");

/* ---- Laws ---- */

static inline bool law_fanout_fnv_empty(void) CARAT_LAW("proposed") {
  return fanout_fnv1a64(nullptr, 0) == fanout_fnv_offset;
}

static inline bool law_fanout_fnv_one_byte(uint8_t b) CARAT_LAW("proposed") {
  return fanout_fnv1a64(&b, 1) == carat_wrap_mul_u64(fanout_fnv_offset ^ (uint64_t)b, fanout_fnv_prime);
}

static inline bool law_fanout_fnv_two_bytes(uint8_t a, uint8_t b) CARAT_LAW("proposed") {
  const uint8_t p[2] = {a, b};
  uint64_t h = carat_wrap_mul_u64(fanout_fnv_offset ^ (uint64_t)a, fanout_fnv_prime);
  h = carat_wrap_mul_u64(h ^ (uint64_t)b, fanout_fnv_prime);
  return fanout_fnv1a64(p, 2) == h;
}

static inline bool law_fanout_empty_is_zero(void) CARAT_LAW("proposed") {
  return fanout_checksum(nullptr, nullptr, 0) == 0;
}

static inline bool law_fanout_single_is_hash(uint8_t b) CARAT_LAW("proposed") {
  const uint8_t *bufs[1] = {&b};
  const size_t lens[1] = {1};
  return fanout_checksum(bufs, lens, 1) == fanout_fnv1a64(&b, 1);
}

static inline bool law_fanout_pair_is_sum(uint8_t a, uint8_t b) CARAT_LAW("proposed") {
  const uint8_t *bufs[2] = {&a, &b};
  const size_t lens[2] = {1, 1};
  return fanout_checksum(bufs, lens, 2) ==
         carat_wrap_add_u64(fanout_fnv1a64(&a, 1), fanout_fnv1a64(&b, 1));
}

static inline bool law_fanout_order_free(uint8_t a, uint8_t b) CARAT_LAW("proposed") {
  const uint8_t *ab[2] = {&a, &b};
  const uint8_t *ba[2] = {&b, &a};
  const size_t lens[2] = {1, 1};
  return fanout_checksum(ab, lens, 2) == fanout_checksum(ba, lens, 2);
}

static inline bool law_fanout_empty_buffer_counts(void) CARAT_LAW("proposed") {
  const uint8_t *bufs[1] = {nullptr};
  const size_t lens[1] = {0};
  return fanout_checksum(bufs, lens, 1) == fanout_fnv_offset;
}

#endif /* FANOUT_H */
```

```c
/* fanout.c: one task per buffer, at most fanout_limit running, combined in index order. */
#include "fanout.h"

#include "carat_task.h"

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash;
} fanout_job_;

uint64_t fanout_fnv1a64(const uint8_t *p, size_t n) {
  uint64_t h = fanout_fnv_offset;
  if (p == nullptr) return h;
  for (size_t i = 0; i < n; i++) {
    h ^= (uint64_t)p[i];
    h = carat_wrap_mul_u64(h, fanout_fnv_prime);
  }
  return h;
}

/* Each job writes only its own slot. */
static void fanout_run_(void *job) {
  fanout_job_ *j = job;
  j->hash = fanout_fnv1a64(j->buf, j->len);
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n == 0 || bufs == nullptr || lens == nullptr) return 0;

  uint64_t sum = 0;
  size_t done = 0;
  while (done < n) {
    size_t left = n - done;
    size_t count = left < fanout_max_bufs ? left : fanout_max_bufs;

    fanout_job_ jobs[fanout_max_bufs];
    for (size_t i = 0; i < count; i++) {
      jobs[i] = (fanout_job_){.buf = bufs[done + i], .len = lens[done + i], .hash = 0};
    }

    carat_scope s;
    carat_scope_open(&s, fanout_limit);
    for (size_t i = 0; i < count; i++) {
      if (!carat_scope_spawn(&s, fanout_run_, &jobs[i])) fanout_run_(&jobs[i]);
    }
    carat_scope_close(&s);

    /* Combine after the join, in index order: independent of scheduling. */
    for (size_t i = 0; i < count; i++) {
      sum = carat_wrap_add_u64(sum, jobs[i].hash);
    }
    done += count;
  }
  return sum;
}
```
