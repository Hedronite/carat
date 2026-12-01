/* carat_task.h: structured concurrency (Hedron §8), as a library.
 *
 * parallel: carat_par_for, fork-join over disjoint indices; deterministic.
 * tasks:    carat_scope, no child outlives its scope; an optional child limit
 *           makes spawn wait when full (backpressure).
 *
 * C has no closures, so a job is a function pointer plus a pointer to a job
 * the caller owns until the scope closes. That is the weakest point of the
 * dialect; see CASE.md §5 (cons) and the typed wrappers below.
 */
#ifndef CARAT_TASK_H
#define CARAT_TASK_H

#include "carat.h"

#if !defined(CARAT_PURE)
#include <pthread.h>
#endif

#define CARAT_SCOPE_MAX 64

typedef void (*carat_job_fn)(void *job);

typedef struct carat_scope carat_scope;
typedef struct {
  carat_scope *_scope;
  carat_job_fn _fn;
  void *_job;
  bool _started;
#if !defined(CARAT_PURE)
  pthread_t _thread;
#endif
} carat_child_;

struct carat_scope {
#if !defined(CARAT_PURE)
  pthread_mutex_t _mu;
  pthread_cond_t _cv;
#endif
  carat_child_ _children[CARAT_SCOPE_MAX];
  unsigned _spawned;
  unsigned _running;
  unsigned _limit;
};

void carat_scope_open(carat_scope *s, unsigned limit) CARAT_LIB("tasks")
    CARAT_COST("alloc=0,copy=0,sync=0");
/* Returns false when the scope already holds CARAT_SCOPE_MAX children. */
/* Not alloc=0: starting a thread allocates its stack. */
[[nodiscard]] bool carat_scope_spawn(carat_scope *s, carat_job_fn fn, void *job) CARAT_LIB("tasks")
    CARAT_COST("copy=0,sync=0");
/* Waits for every child. After close, the jobs are the caller's again. */
void carat_scope_close(carat_scope *s) CARAT_LIB("tasks") CARAT_COST("alloc=0,copy=0,sync=0");

typedef void (*carat_index_fn)(size_t i, void *ctx);
/* Calls fn(i, ctx) for every i in [0, n). Each i must write only its own
 * slot of ctx's output; the result is then independent of scheduling. */
void carat_par_for(size_t n, carat_index_fn fn, void *ctx) CARAT_LIB("parallel")
    CARAT_COST("copy=0,sync=0"); /* fork-join counts no sync (Hedron §8.1); threads allocate */

#endif
