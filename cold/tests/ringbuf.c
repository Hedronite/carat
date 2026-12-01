#include <stdio.h>
#include "ringbuf.h"
int main(void) {
  ringbuf r;
  ringbuf_init(&r);
  uint32_t v;
  if (ringbuf_len(&r) != 0 || ringbuf_pop(&r, &v)) return 1;
  for (uint32_t i = 1; i <= 64; i++) if (!ringbuf_push(&r, i)) return 2;
  if (ringbuf_push(&r, 65) || ringbuf_len(&r) != 64) return 3;
  for (uint32_t i = 1; i <= 64; i++) if (!ringbuf_pop(&r, &v) || v != i) return 4;
  if (ringbuf_pop(&r, &v)) return 5;
  /* wrap-around against a model */
  uint32_t model[64]; size_t head = 0, len = 0; uint64_t x = 7;
  for (uint32_t k = 0; k < 5000; k++) {
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    if (x % 3) {
      bool ok = ringbuf_push(&r, k);
      if (ok != (len < 64)) return 6;
      if (ok) { model[(head + len) % 64] = k; len++; }
    } else {
      bool ok = ringbuf_pop(&r, &v);
      if (ok != (len > 0)) return 7;
      if (ok) { if (v != model[head]) return 8; head = (head + 1) % 64; len--; }
    }
    if (ringbuf_len(&r) != len) return 9;
  }
  puts("ok");
  return 0;
}
