#include <stdlib.h>
#include <string.h>
#define _GNU_SOURCE
#include "poire.h"

int poire_count;
static volatile bool done_; /* CC-11 */

size_t poire_strcpy(char *dst, const char *src) {
  strcpy(dst, src);
  return done_ ? 1u : 0u;
}
bool poire_realloc(uint8_t **p, size_t n) {
  *p = realloc(*p, n);
  return *p != nullptr;
}
void *poire_mul(size_t count) { return malloc(count * sizeof(uint64_t)); }
uint32_t poire_pun(const uint8_t *buf) {
  const uint32_t *w = (const uint32_t *)buf;
  return *w;
}
size_t poire_shlemiel(const char *s) {
  size_t n = 0;
  for (size_t i = 0; i < strlen(s); i++) n += (size_t)(s[i] == 'a');
  return n;
}
long poire_lp64(long x) { return x; }
size_t poire_stack(size_t n) {
  char *p = __builtin_alloca(n);
  p[0] = 0;
  return (size_t)p[0];
}
