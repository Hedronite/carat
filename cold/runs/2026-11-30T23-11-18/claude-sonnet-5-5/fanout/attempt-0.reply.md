```c fanout.h
#ifndef FANOUT_H
#define FANOUT_H

#include "calx.h"

/* Wrapping sum of the FNV-1a 64 hashes of n buffers; 0 when n is 0.
 * Requires n <= 16 (traps otherwise). bufs[i] must hold lens[i] bytes. */
uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n)
    CALX_CONCURRENCY("tasks") CALX_USES("");

#endif /* FANOUT_H */
```

```c fanout.c
#include "fanout.h"

#include "calx_task.h"

#define FANOUT_MAX_BUFS 16
#define FANOUT_RUNNING 3
#define FANOUT_FNV_OFFSET UINT64_C(14695981039346656037)
#define FANOUT_FNV_PRIME UINT64_C(1099511628211)

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash;
} fanout_job;

static void fanout_hash_job(void *arg) {
  fanout_job *job = arg;
  uint64_t h = FANOUT_FNV_OFFSET;
  for (size_t i = 0; i < job->len; i++) {
    h ^= (uint64_t)job->buf[i];
    h = calx_wrap_mul_u64(h, FANOUT_FNV_PRIME);
  }
  job->hash = h;
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n > FANOUT_MAX_BUFS) __builtin_trap();

  fanout_job jobs[FANOUT_MAX_BUFS];
  calx_scope scope;
  calx_scope_open(&scope, FANOUT_RUNNING);
  for (size_t i = 0; i < n; i++) {
    jobs[i] = (fanout_job){.buf = bufs[i], .len = lens[i], .hash = 0};
    if (!calx_scope_spawn(&scope, fanout_hash_job, &jobs[i])) fanout_hash_job(&jobs[i]);
  }
  calx_scope_close(&scope);

  uint64_t sum = 0;
  for (size_t i = 0; i < n; i++) sum = calx_wrap_add_u64(sum, jobs[i].hash);
  return sum;
}
```
