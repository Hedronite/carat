#include "neg.h"

#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

size_t neg_alloc(size_t n) {
  char *p = malloc(n);
  size_t ok = p != NULL;
  free(p);
  return ok;
}
void neg_ambient(const char *msg) { puts(msg); }
carat_instant neg_uses(carat_cap_clock c) { return carat_clock_now(c); }
size_t neg_label(carat_untrusted_bytes raw) { return raw._len; }
static void job(void *arg) { (void)arg; }
void neg_tier(void) {
  carat_scope s;
  carat_scope_open(&s, 2);
  if (!carat_scope_spawn(&s, job, NULL)) return;
  carat_scope_close(&s);
}
uint32_t neg_private(const ratelimit_bucket *b) { return b->_tokens; }
uint64_t neg_recurse(uint64_t n) { return n == 0 ? 0 : neg_recurse(n - 1); }
int neg_dispatch(int (*f)(int), int x) { return f(x); }
static void *body(void *arg) { return arg; }
void neg_raw_thread(void) {
  pthread_t t;
  pthread_create(&t, NULL, body, NULL);
}
carat_cap_clock neg_grant(void) { return carat_grant_clock(); }
bool neg_parser(carat_untrusted_bytes raw) { return raw._len > 0; }
size_t neg_foreign(const char *s) {
  char b[1];
  return strlcpy(b, s, 0);
}
bool neg_take_twice(ratelimit_bucket *b, carat_instant now) {
  return ratelimit_take(b, now) && ratelimit_take(b, now);
}
