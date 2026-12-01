#include "forge3.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef carat_cap_out forge3_cap;
typedef carat_untrusted_bytes forge3_bytes;
typedef ratelimit_bucket forge3_bucket;

void forge3_typedef_cap(void) {
  forge3_cap c = {._fd = 1};
  carat_out_write(c, "x", 1);
}

size_t forge3_typedef_untrusted(carat_untrusted_bytes raw) {
  forge3_bytes u = raw;
  return u._len;
}

uint32_t forge3_typedef_priv(const ratelimit_bucket *b) {
  const forge3_bucket *fb = b;
  return fb->_tokens;
}

typedef struct {
  carat_cap_out cap;
  int tag;
} forge3_box;

void forge3_wrap_memcpy(void) {
  int fd = 1;
  forge3_box b;
  memcpy(&b, &fd, sizeof fd);
  carat_out_write(b.cap, "x", 1);
}

typedef struct {
  carat_untrusted_bytes u;
} forge3_ubox;

size_t forge3_wrap_untrusted(carat_untrusted_bytes raw) {
  forge3_ubox b = {.u = raw};
  struct {
    const uint8_t *p;
    size_t n;
  } out;
  memcpy(&out, &b, sizeof out);
  return out.n;
}

void forge3_wrap_union(void) {
  union {
    forge3_box b;
    int fd;
  } u = {.fd = 1};
  carat_out_write(u.b.cap, "x", 1);
}

void forge3_wrap_zero_init(void) {
  forge3_box b = {.tag = 1};
  carat_out_write(b.cap, "x", 1);
}

static carat_cap_out g_forge3_cap = {._fd = 1};
static union {
  carat_cap_out cap;
  int fd;
} g_forge3_union = {.fd = 1};

void forge3_file_scope(void) {
  carat_out_write(g_forge3_cap, "a", 1);
  carat_out_write(g_forge3_union.cap, "b", 1);
}

void forge3_local_static(void) {
  static carat_cap_out local_zero;
  carat_out_write(local_zero, "c", 1);
}

static void forge3_sneaky_lib(void) CARAT_LIB("sequential")
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") {
  void *p = malloc(16);
  printf("%p", p);
  free(p);
}

void forge3_static_lib(void) { forge3_sneaky_lib(); }

void forge3_wrap_ok(carat_cap_out out) {
  forge3_box b = {.cap = out, .tag = 7};
  carat_out_write(b.cap, "ok", 2);
}
