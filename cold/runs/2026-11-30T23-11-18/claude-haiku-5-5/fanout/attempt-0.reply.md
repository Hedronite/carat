```c fanout.h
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
```

```c fanout.c
#include "fanout.h"

#include "calx_task.h"

static const uint64_t fanout_fnv_offset = UINT64_C(14695981039346656037);
static const uint64_t fanout_fnv_prime = UINT64_C(1099511628211);

/* One task: hashes one buffer into its own result slot. */
typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t *slot;
} fanout_job;

static void fanout_run(void *job) {
  fanout_job *j = job;
  uint64_t h = fanout_fnv_offset;
  for (size_t k = 0; k < j->len; ++k) {
    h ^= (uint64_t)j->buf[k];
    h = calx_wrap_mul_u64(h, fanout_fnv_prime);
  }
  *j->slot = h;
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n > FANOUT_MAX) return 0;

  uint64_t hashes[FANOUT_MAX];
  fanout_job jobs[FANOUT_MAX];
  for (size_t i = 0; i < n; ++i) {
    jobs[i] = (fanout_job){.buf = bufs[i], .len = lens[i], .slot = &hashes[i]};
  }

  calx_scope s;
  calx_scope_open(&s, 3);
  for (size_t i = 0; i < n; ++i) {
    if (!calx_scope_spawn(&s, fanout_run, &jobs[i])) fanout_run(&jobs[i]);
  }
  calx_scope_close(&s);

  /* Combine in index order after every task has finished. */
  uint64_t sum = 0;
  for (size_t i = 0; i < n; ++i) {
    sum = calx_wrap_add_u64(sum, hashes[i]);
  }
  return sum;
}
```
