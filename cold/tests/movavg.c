#include <stdio.h>
#include "movavg.h"
int main(void) {
  movavg m;
  movavg_init(&m);
  uint32_t win[8]; size_t cnt = 0; uint64_t x = 5;
  for (int k = 0; k < 20000; k++) {
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    uint32_t s = (k % 5 == 0) ? 0xFFFFFFFFu : (uint32_t)x;
    win[cnt % 8] = s; cnt++;
    size_t w = cnt < 8 ? cnt : 8;
    uint64_t sum = 0;
    for (size_t i = 0; i < w; i++) sum += win[i];
    uint32_t want = (uint32_t)(sum / w);
    uint32_t got = movavg_add(&m, s);
    if (got != want) { printf("k=%d got %u want %u\n", k, got, want); return 1; }
  }
  puts("ok");
  return 0;
}
