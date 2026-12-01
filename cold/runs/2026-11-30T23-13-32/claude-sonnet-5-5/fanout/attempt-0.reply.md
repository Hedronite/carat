```c fanout.h
#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* Largest number of buffers accepted by one call. */
enum { FANOUT_MAX = 16 };

/* Wrapping sum of the FNV-1a 64 hashes of n buffers; 0 when n is 0.
 * Requires n <= FANOUT_MAX (traps otherwise). bufs[i] must point to
 * lens[i] readable bytes. The result does not depend on scheduling. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
```

```c fanout.c
#include "fanout.h"

#include "calx_task.h"

enum { RUNNING_LIMIT = 3 };

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash; /* written only by the task that owns this job */
} hash_job;

static void hash_run(void *arg) {
  hash_job *job = arg;
  uint64_t h = UINT64_C(14695981039346656037);
  for (size_t i = 0; i < job->len; i++) {
    h ^= (uint64_t)job->buf[i];
    h = calx_wrap_mul_u64(h, UINT64_C(1099511628211));
  }
  job->hash = h;
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n > FANOUT_MAX) __builtin_trap();

  hash_job jobs[FANOUT_MAX];
  calx_scope scope;
  calx_scope_open(&scope, RUNNING_LIMIT);
  for (size_t i = 0; i < n; i++) {
    jobs[i] = (hash_job){.buf = bufs[i], .len = lens[i], .hash = 0};
    if (!calx_scope_spawn(&scope, hash_run, &jobs[i])) hash_run(&jobs[i]);
  }
  calx_scope_close(&scope);

  uint64_t sum = 0;
  for (size_t i = 0; i < n; i++) sum = calx_wrap_add_u64(sum, jobs[i].hash);
  return sum;
}
```
