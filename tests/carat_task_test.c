#include <stdatomic.h>
#include <time.h>

#include "carat_task.h"
#include "check.h"

/* Backpressure: with a limit of 3, no more than 3 children ever run at once. */
static atomic_int running_, peak_;
static void busy(void *job) {
  (void)job;
  int now = atomic_fetch_add(&running_, 1) + 1;
  int p = atomic_load(&peak_);
  while (now > p && !atomic_compare_exchange_weak(&peak_, &p, now)) {
  }
  struct timespec ts = {0, 2000000};
  nanosleep(&ts, nullptr);
  atomic_fetch_sub(&running_, 1);
}
static void bump(void *job) { *(int *)job += 1; }
static void square(size_t i, void *ctx) { ((uint64_t *)ctx)[i] = (uint64_t)i * i; }
int main(void) {
  int jobs[70] = {0};
  carat_scope s;
  carat_scope_open(&s, 3);
  int spawned = 0;
  for (int i = 0; i < 70; i++)
    if (carat_scope_spawn(&s, bump, &jobs[i])) spawned++;
  carat_scope_close(&s);
  CHECK(spawned == CARAT_SCOPE_MAX); /* the 65th child is refused */
  int sum = 0;
  for (int i = 0; i < 70; i++) sum += jobs[i];
  CHECK(sum == CARAT_SCOPE_MAX);
  carat_scope_open(&s, 0); /* 0 means no limit beyond CARAT_SCOPE_MAX */
  CHECK(carat_scope_spawn(&s, bump, &jobs[0]));
  carat_scope_close(&s);
  CHECK(jobs[0] == 2);
  carat_scope lim;
  carat_scope_open(&lim, 3);
  for (int i = 0; i < 24; i++) CHECK(carat_scope_spawn(&lim, busy, nullptr));
  carat_scope_close(&lim);
  CHECK(atomic_load(&peak_) == 3); /* the limit is reached and never exceeded */
  uint64_t sq[100] = {0};
  carat_par_for(100, square, sq);
  int ok = 1;
  for (size_t i = 0; i < 100; i++) ok &= sq[i] == i * i;
  CHECK(ok);
  carat_par_for(0, square, sq);
  carat_par_for(3, square, sq); /* fewer items than workers */
  CHECK(sq[2] == 4);
  return CHECK_DONE();
}
