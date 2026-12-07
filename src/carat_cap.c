#if defined(__linux__)
#define _POSIX_C_SOURCE 200809L
#endif

#include "carat_cap.h"

#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

carat_cap_clock carat_grant_clock(void) { return (carat_cap_clock){._granted = 1}; }
carat_cap_out carat_grant_out(void) { return (carat_cap_out){._fd = 1}; }

carat_instant carat_clock_now(carat_cap_clock c) {
  (void)c;
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return (carat_instant){.sec = (uint64_t)ts.tv_sec, .nsec = (uint32_t)ts.tv_nsec};
}

void carat_out_write(carat_cap_out o, const char *s, size_t n) {
  size_t off = 0;
  while (off < n) {
    ssize_t w = write(o._fd, s + off, n - off);
    if (w <= 0) return;
    off += (size_t)w;
  }
}

void carat_out_u64(carat_cap_out o, const char *label, uint64_t v) {
  char buf[96];
  int n = snprintf(buf, sizeof buf, "%s%llu\n", label, (unsigned long long)v);
  if (n > 0) carat_out_write(o, buf, (size_t)n < sizeof buf ? (size_t)n : sizeof buf - 1);
}
