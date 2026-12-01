/* checks/zlib_check.c: raises two zlib assumptions from assumed to checked.
 * Prints one JSON line: the run artefact. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "foreign/zlib.carat.h"

static uint64_t rng_;
static uint64_t next_(void) {
  rng_ ^= rng_ << 13;
  rng_ ^= rng_ >> 7;
  rng_ ^= rng_ << 17;
  return rng_;
}

/* Returns 0 on success, 1 roundtrip mismatch, 2 bound exceeded, 3 zlib error. */
static int one(const uint8_t *x, size_t n, uint8_t *z, size_t zcap, uint8_t *y) {
  uLongf zn = (uLongf)zcap;
  if (compress2(z, &zn, x, (uLong)n, Z_BEST_SPEED) != Z_OK) return 3;
  if (zn > compressBound((uLong)n)) return 2;
  uLongf yn = (uLongf)n;
  if (uncompress(y, &yn, z, zn) != Z_OK) return 3;
  if (yn != n || (n && memcmp(x, y, n) != 0)) return 1;
  return 0;
}

int main(int argc, char **argv) {
  uint64_t seed = argc > 1 ? strtoull(argv[1], NULL, 10) : 0xC0FFEEu;
  unsigned samples = argc > 2 ? (unsigned)strtoul(argv[2], NULL, 10) : 1000;
  rng_ = seed ? seed : 1;
  enum { MAXN = 1 << 16 };
  static uint8_t x[MAXN], y[MAXN], z[MAXN + MAXN / 8 + 64];
  unsigned failures = 0;
  size_t worst = 0, total = 0;
  for (unsigned s = 0; s < samples; s++) {
    size_t n = (size_t)(next_() % MAXN);
    unsigned mode = (unsigned)(next_() % 3); /* random, low-entropy, repetitive */
    for (size_t i = 0; i < n; i++)
      x[i] = mode == 0 ? (uint8_t)next_() : mode == 1 ? (uint8_t)(next_() % 4) : (uint8_t)(i % 17);
    int r = one(x, n, z, sizeof z, y);
    if (r) {
      /* shrink: halve the input while it still fails */
      size_t m = n;
      while (m > 1 && one(x, m / 2, z, sizeof z, y) == r) m /= 2;
      printf("{\"check\":\"zlib\",\"grade\":\"refuted\",\"seed\":%llu,\"sample\":%u,\"kind\":%d,"
             "\"shrunk_len\":%zu}\n",
             (unsigned long long)seed, s, r, m);
      failures++;
      break;
    }
    total += n;
    if (n > worst) worst = n;
  }
  if (!failures)
    printf(
        "{\"check\":\"zlib\",\"assumptions\":[\"zlib_roundtrip\",\"zlib_bound\"],\"grade\":"
        "\"checked\",\"seed\":%llu,\"samples\":%u,\"bytes\":%zu,\"max_len\":%zu,\"zlib\":\"%s\"}\n",
        (unsigned long long)seed, samples, total, worst, zlibVersion());
  return failures ? 1 : 0;
}
