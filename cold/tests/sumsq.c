#include <stdio.h>
#include "sumsq.h"
static uint32_t xs[1 << 20];
int main(void) {
  uint64_t x = 99;
  size_t sizes[] = {0, 1, 7, 8, 9, 1000, 1 << 20};
  for (size_t s = 0; s < sizeof sizes / sizeof sizes[0]; s++) {
    size_t n = sizes[s];
    uint64_t want = 0;
    for (size_t i = 0; i < n; i++) {
      x ^= x << 13; x ^= x >> 7; x ^= x << 17;
      xs[i] = (uint32_t)(x & 0xFFFFu);
      want += (uint64_t)xs[i] * xs[i];
    }
    if (n == (1u << 20)) for (size_t i = 0; i < n; i++) { xs[i] = 65535; }
    if (n == (1u << 20)) want = (uint64_t)65535 * 65535 * n;
    uint64_t got = sumsq_parallel(xs, n);
    if (got != want) { printf("n=%zu got %llu want %llu\n", n, (unsigned long long)got, (unsigned long long)want); return 1; }
  }
  puts("ok");
  return 0;
}
