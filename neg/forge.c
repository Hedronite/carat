#include "forge.h"

#include <string.h>

void forge_designated(void) {
  carat_cap_out o = {._fd = 2};
  (void)o;
}
void forge_positional(void) {
  carat_cap_out o = {2};
  (void)o;
}
void forge_memset(void) {
  carat_cap_out o;
  memset(&o, 0, sizeof o);
  (void)o;
}
void forge_cast(int *p) {
  carat_cap_out o = *(carat_cap_out *)p;
  (void)o;
}
size_t forge_launder(carat_untrusted_bytes raw) {
  const size_t *len = (const size_t *)((const char *)&raw + sizeof(const uint8_t *));
  return *len;
}
size_t forge_union(carat_untrusted_bytes raw) {
  union {
    carat_untrusted_bytes u;
    struct {
      const uint8_t *p;
      size_t n;
    } plain;
  } pun = {.u = raw};
  return pun.plain.n;
}
