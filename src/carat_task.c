#include "carat_task.h"

#if defined(CARAT_PURE)
/* Pure modus (wasm32, no imports): everything runs on one thread, in order.
 * The par_for contract makes the result identical to the native build. */
void carat_scope_open(carat_scope *s, unsigned limit) { *s = (carat_scope){._limit = limit}; }
bool carat_scope_spawn(carat_scope *s, carat_job_fn fn, void *job) {
  if (s->_spawned >= CARAT_SCOPE_MAX) return false;
  s->_spawned++;
  fn(job);
  return true;
}
void carat_scope_close(carat_scope *s) { s->_running = 0; }
void carat_par_for(size_t n, carat_index_fn fn, void *ctx) {
  for (size_t i = 0; i < n; i++) fn(i, ctx);
}

#else

static void *run_child(void *arg) {
  carat_child_ *c = arg;
  c->_fn(c->_job);
  pthread_mutex_lock(&c->_scope->_mu);
  c->_scope->_running--;
  pthread_cond_broadcast(&c->_scope->_cv);
  pthread_mutex_unlock(&c->_scope->_mu);
  return nullptr;
}

void carat_scope_open(carat_scope *s, unsigned limit) {
  *s = (carat_scope){._limit = limit == 0 ? CARAT_SCOPE_MAX : limit};
  pthread_mutex_init(&s->_mu, nullptr);
  pthread_cond_init(&s->_cv, nullptr);
}

bool carat_scope_spawn(carat_scope *s, carat_job_fn fn, void *job) {
  pthread_mutex_lock(&s->_mu);
  if (s->_spawned >= CARAT_SCOPE_MAX) {
    pthread_mutex_unlock(&s->_mu);
    return false;
  }
  while (s->_running >= s->_limit) pthread_cond_wait(&s->_cv, &s->_mu);
  carat_child_ *c = &s->_children[s->_spawned++];
  *c = (carat_child_){._scope = s, ._fn = fn, ._job = job};
  s->_running++;
  pthread_mutex_unlock(&s->_mu);
  if (pthread_create(&c->_thread, nullptr, run_child, c) == 0) {
    c->_started = true;
  } else {
    run_child(c); /* could not start a thread: run inline, same result */
  }
  return true;
}

void carat_scope_close(carat_scope *s) {
  for (unsigned i = 0; i < s->_spawned; i++)
    if (s->_children[i]._started) pthread_join(s->_children[i]._thread, nullptr);
  pthread_cond_destroy(&s->_cv);
  pthread_mutex_destroy(&s->_mu);
}

typedef struct {
  size_t n, start, stride;
  carat_index_fn fn;
  void *ctx;
} strip;

static void run_strip(void *arg) {
  strip *st = arg;
  for (size_t i = st->start; i < st->n; i += st->stride) st->fn(i, st->ctx);
}

void carat_par_for(size_t n, carat_index_fn fn, void *ctx) {
  enum { WORKERS = 8 };
  strip strips[WORKERS];
  carat_scope s;
  carat_scope_open(&s, WORKERS);
  size_t w = n < WORKERS ? n : WORKERS;
  for (size_t k = 0; k < w; k++) {
    strips[k] = (strip){.n = n, .start = k, .stride = w, .fn = fn, .ctx = ctx};
    if (!carat_scope_spawn(&s, run_strip, &strips[k])) run_strip(&strips[k]);
  }
  carat_scope_close(&s);
}
#endif
