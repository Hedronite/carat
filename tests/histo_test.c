#include "check.h"
#include "histo.h"
static uint8_t data[100003];
int main(void) {
  uint64_t h[256], ref[256] = {0};
  for (size_t i = 0; i < sizeof data; i++) {
    data[i] = (uint8_t)((i * 31u + 7u) & 0xFFu);
    ref[data[i]]++;
  }
  histo_bytes(data, sizeof data, h);
  int same = 1;
  for (int b = 0; b < 256; b++) same &= h[b] == ref[b];
  CHECK(same);
  histo_bytes(data, 3, h); /* fewer bytes than chunks */
  uint64_t total = 0;
  for (int b = 0; b < 256; b++) total += h[b];
  CHECK(total == 3);
  /* An independent FNV-1a over the counts, little-endian, must agree. */
  uint64_t d = 14695981039346656037ull;
  for (int b = 0; b < 256; b++)
    for (int i = 0; i < 8; i++) {
      d ^= (ref[b] >> (8 * i)) & 0xFFu;
      d = (uint64_t)(((unsigned __int128)d * 1099511628211ull) & 0xFFFFFFFFFFFFFFFFull);
    }
  CHECK(histo_digest(ref) == d);
  printf("digest %llu\n", (unsigned long long)histo_digest(ref));
  return CHECK_DONE();
}
