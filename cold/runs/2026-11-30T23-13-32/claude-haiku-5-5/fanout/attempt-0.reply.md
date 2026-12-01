```c fanout.h
#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
```

```c fanout.c
#include "fanout.h"
#include "calx_task.h"

#define FANOUT_MAX_N 16u
#define FANOUT_LIMIT 3u
#define FANOUT_FNV_OFFSET UINT64_C(14695981039346656037)
#define FANOUT_FNV_PRIME UINT64_C(1099511628211)

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t *out; /* the caller's slot for this job; written by exactly one task */
} fanout_job;

static uint64_t fanout_fnv1a64(const uint8_t *p, size_t n) {
  uint64_t h = FANOUT_FNV_OFFSET;
  for (size_t i = 0; i < n; i++) {
    h ^= (uint64_t)p[i];
    h = calx_wrap_mul_u64(h, FANOUT_FNV_PRIME);
  }
  return h;
}

static void fanout_run(void *job_p) {
  fanout_job *job = job_p;
  *job->out = fanout_fnv1a64(job->buf, job->len);
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  /* Precondition: n <= 16. The arrays below are sized for it; violating it traps. */
  if (n > FANOUT_MAX_N) __builtin_trap();
  if (n == 0) return 0;

  uint64_t results[FANOUT_MAX_N];
  fanout_job jobs[FANOUT_MAX_N];

  calx_scope s;
  calx_scope_open(&s, FANOUT_LIMIT);
  for (size_t i = 0; i < n; i++) {
    jobs[i].buf = bufs[i];
    jobs[i].len = lens[i];
    jobs[i].out = &results[i];
    if (!calx_scope_spawn(&s, fanout_run, &jobs[i])) fanout_run(&jobs[i]);
  }
  /* Jobs and result slots stay alive until every child has finished. */
  calx_scope_close(&s);

  /* Combine the slots in index order; the wrapping sum is scheduling-independent. */
  uint64_t sum = 0;
  for (size_t i = 0; i < n; i++) sum = calx_wrap_add_u64(sum, results[i]);
  return sum;
}
```
