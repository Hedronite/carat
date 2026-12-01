#include <stdio.h>
#include "fanout.h"
static uint64_t fnv(const uint8_t *p, size_t n) {
  uint64_t h = 14695981039346656037ull;
  for (size_t i = 0; i < n; i++) { h ^= p[i]; h = carat_wrap_mul_u64(h, 1099511628211ull); }
  return h;
}
static uint8_t store[16][4096];
int main(void) {
  const uint8_t *bufs[16]; size_t lens[16]; uint64_t x = 3;
  for (size_t n = 0; n <= 16; n += 4) {
    uint64_t want = 0;
    for (size_t b = 0; b < n; b++) {
      lens[b] = (b * 977) % 4096;
      for (size_t i = 0; i < lens[b]; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; store[b][i] = (uint8_t)(x & 0xFF); }
      bufs[b] = store[b];
      want = carat_wrap_add_u64(want, fnv(store[b], lens[b]));
    }
    uint64_t got = fanout_checksum(bufs, lens, n);
    if (got != want) { printf("n=%zu got %llu want %llu\n", n, (unsigned long long)got, (unsigned long long)want); return 1; }
  }
  puts("ok");
  return 0;
}
