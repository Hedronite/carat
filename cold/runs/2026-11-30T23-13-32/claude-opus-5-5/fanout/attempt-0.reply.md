```c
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
```

```c
/* fanout.c: the habit. */
#include "fanout.h"
#include "calx_task.h"

#define FANOUT_BATCH_ 16u
#define FANOUT_LIMIT_ 3u
#define FANOUT_FNV_OFFSET_ UINT64_C(14695981039346656037)
#define FANOUT_FNV_PRIME_ UINT64_C(1099511628211)

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash; /* written only by this job's task */
} hash_job;

static uint64_t fnv1a64(const uint8_t *buf, size_t len) {
  uint64_t h = FANOUT_FNV_OFFSET_;
  for (size_t i = 0; i < len; i++) {
    h ^= (uint64_t)buf[i];
    h = calx_wrap_mul_u64(h, FANOUT_FNV_PRIME_);
  }
  return h;
}

static void run_hash_job(void *job) {
  hash_job *j = (hash_job *)job;
  j->hash = fnv1a64(j->buf, j->len);
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n == 0) return 0;

  uint64_t sum = 0;
  size_t base = 0;
  /* n <= 16 is the contract, so this runs once; larger n is handled in
   * batches of 16 so no job array is ever overrun. */
  while (base < n) {
    size_t remaining = n - base;
    size_t count = remaining < FANOUT_BATCH_ ? remaining : FANOUT_BATCH_;

    hash_job jobs[FANOUT_BATCH_];
    for (size_t i = 0; i < count; i++) {
      jobs[i].buf = bufs[base + i];
      jobs[i].len = lens[base + i];
      jobs[i].hash = 0;
    }

    calx_scope s;
    calx_scope_open(&s, FANOUT_LIMIT_);
    for (size_t i = 0; i < count; i++) {
      if (!calx_scope_spawn(&s, run_hash_job, &jobs[i])) run_hash_job(&jobs[i]);
    }
    calx_scope_close(&s);

    /* Combine slots in index order after every child has finished. */
    for (size_t i = 0; i < count; i++) {
      sum = calx_wrap_add_u64(sum, jobs[i].hash);
    }

    base += count;
  }
  return sum;
}
```
