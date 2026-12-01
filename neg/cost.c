#include "cost.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

void cost_var_memcpy(uint8_t *dst, const uint8_t *src, size_t n) { memcpy(dst, src, n); }

void cost_const_memcpy_ok(uint8_t *dst, const uint8_t *src) { memcpy(dst, src, 8); }

static void cost_hidden_worker(carat_cap_out out) {
  void *p = malloc(8);
  free(p);
  pthread_mutex_t mu;
  pthread_mutex_init(&mu, nullptr);
  pthread_mutex_lock(&mu);
  pthread_mutex_unlock(&mu);
  pthread_mutex_destroy(&mu);
  carat_out_write(out, "hi", 2);
}

static void (*const cost_tbl[1])(carat_cap_out) = {cost_hidden_worker};

void cost_hidden_table(carat_cap_out out) { cost_tbl[0](out); }

static int cmp_u32(const void *a, const void *b) {
  uint32_t x = *(const uint32_t *)a;
  uint32_t y = *(const uint32_t *)b;
  return (x > y) - (x < y);
}

void cost_qsort_dispatch(uint32_t *a, size_t n) { qsort(a, n, sizeof *a, cmp_u32); }
