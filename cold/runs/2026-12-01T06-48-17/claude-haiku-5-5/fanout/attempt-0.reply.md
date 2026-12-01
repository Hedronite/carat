```c fanout.h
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
```

```c fanout.c
#include "fanout.h"

#include "carat_task.h"

static constexpr size_t FANOUT_MAX_BUFS = 16;
static constexpr unsigned FANOUT_LIMIT = 3;
static constexpr uint64_t FANOUT_FNV_OFFSET = UINT64_C(14695981039346656037);
static constexpr uint64_t FANOUT_FNV_PRIME = UINT64_C(1099511628211);

struct fanout_job {
  const uint8_t *p;
  size_t len;
  uint64_t *out;
};

static uint64_t fanout_fnv1a(const uint8_t *p, size_t len) {
  uint64_t h = FANOUT_FNV_OFFSET;
  for (size_t k = 0; k < len; k++) {
    h ^= (uint64_t)p[k];
    h = carat_wrap_mul_u64(h, FANOUT_FNV_PRIME);
  }
  return h;
}

static void fanout_run(void *job) {
  struct fanout_job *j = job;
  *j->out = fanout_fnv1a(j->p, j->len);
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  /* Contract: n <= 16. Anything larger returns 0 instead of overrunning the slots. */
  if (n > FANOUT_MAX_BUFS) return 0;

  uint64_t hashes[FANOUT_MAX_BUFS] = {0};
  struct fanout_job jobs[FANOUT_MAX_BUFS];

  carat_scope s;
  carat_scope_open(&s, FANOUT_LIMIT);
  for (size_t i = 0; i < n; i++) {
    jobs[i] = (struct fanout_job){.p = bufs[i], .len = lens[i], .out = &hashes[i]};
    /* If the scope cannot take another child, run this one inline. */
    if (!carat_scope_spawn(&s, fanout_run, &jobs[i])) fanout_run(&jobs[i]);
  }
  /* Every task has finished once the scope closes; the jobs are ours again. */
  carat_scope_close(&s);

  /* Combine the per-index slots in order, so the result is schedule-independent. */
  uint64_t sum = 0;
  for (size_t i = 0; i < n; i++) sum = carat_wrap_add_u64(sum, hashes[i]);
  return sum;
}
```
