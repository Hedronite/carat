/* web/pure.c: the pure modus entry. Built for wasm32 with no libc and no
 * imports, so it can reach no capability: purity by construction. */
#include "histo.h"

static uint8_t data_[1 << 20];
static uint64_t hist_[256];

uint8_t *pure_buffer(void);
uint64_t pure_histo_digest(uint32_t n);

uint8_t *pure_buffer(void) { return data_; }

uint64_t pure_histo_digest(uint32_t n) {
  histo_bytes(data_, n <= sizeof data_ ? n : sizeof data_, hist_);
  return histo_digest(hist_);
}
