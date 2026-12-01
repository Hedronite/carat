/* fanout.c: one task per buffer, at most 3 running, combined in index order. */
#include "fanout.h"

#include "carat_task.h"

enum { fanout_max_bufs_ = 16, fanout_limit_ = 3 };

typedef struct {
  const uint8_t *buf;
  size_t len;
  uint64_t hash;
  bool done;
} fanout_job_;

uint64_t fanout_fnv1a64(const uint8_t *p, size_t n) {
  uint64_t h = fanout_fnv_offset();
  if (p == nullptr) return h;
  const uint64_t prime = fanout_fnv_prime();
  for (size_t i = 0; i < n; i++) {
    h ^= (uint64_t)p[i];
    h = carat_wrap_mul_u64(h, prime);
  }
  return h;
}

/* Each job writes only its own slot, then marks it done. */
static void fanout_run_(void *job) {
  fanout_job_ *j = job;
  j->hash = fanout_fnv1a64(j->buf, j->len);
  j->done = true;
}

uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n) {
  if (n == 0 || bufs == nullptr || lens == nullptr) return 0;

  uint64_t sum = 0;
  size_t done = 0;
  while (done < n) {
    size_t left = n - done;
    size_t count = left < (size_t)fanout_max_bufs_ ? left : (size_t)fanout_max_bufs_;

    fanout_job_ jobs[fanout_max_bufs_];
    for (size_t i = 0; i < count; i++) {
      jobs[i] = (fanout_job_){.buf = bufs[done + i], .len = lens[done + i], .hash = 0, .done = false};
    }

    carat_scope s;
    carat_scope_open(&s, (unsigned)fanout_limit_);
    for (size_t i = 0; i < count; i++) {
      if (!carat_scope_spawn(&s, fanout_run_, &jobs[i])) fanout_run_(&jobs[i]);
    }
    carat_scope_close(&s);

    /* After the join every child is finished and the jobs are ours again.
     * Any job the scope did not run is run here, so the result never depends
     * on what the scope did. Then combine in index order. */
    for (size_t i = 0; i < count; i++) {
      if (!jobs[i].done) fanout_run_(&jobs[i]);
      sum = carat_wrap_add_u64(sum, jobs[i].hash);
    }
    done += count;
  }
  return sum;
}
