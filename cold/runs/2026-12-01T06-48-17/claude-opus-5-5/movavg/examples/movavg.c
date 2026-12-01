#include "movavg.h"

#include <string.h>

static_assert(MOVAVG_WINDOW == 8, "index masking assumes a window of 8");

void movavg_init(movavg *m) {
  memset(m->_buf, 0, sizeof m->_buf);
  m->_pos = 0;
  m->_count = 0;
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  uint32_t pos = m->_pos & 7u;
  m->_buf[pos] = sample;
  m->_pos = (pos + 1u) & 7u;

  if (m->_count < (uint32_t)MOVAVG_WINDOW)
    m->_count += 1u;
  else
    m->_count = (uint32_t)MOVAVG_WINDOW;

  /* Unwritten slots hold 0, so summing all 8 is exact during warm-up.
   * 8 * UINT32_MAX < 2^35: the sum cannot overflow uint64_t. */
  uint64_t sum = 0;
  for (uint32_t i = 0; i < (uint32_t)MOVAVG_WINDOW; i++) sum += (uint64_t)m->_buf[i];

  uint64_t q = sum / (uint64_t)m->_count; /* _count >= 1 here */
  if (q > (uint64_t)UINT32_MAX) q = (uint64_t)UINT32_MAX;
  return (uint32_t)q;
}

uint32_t movavg_count(const movavg *m) {
  return carat_min_u32(m->_count, (uint32_t)MOVAVG_WINDOW);
}
