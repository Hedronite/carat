#include "movavg.h"

void movavg_init(movavg *m) {
  for (uint32_t i = 0u; i < (uint32_t)MOVAVG_WINDOW; i++) {
    m->_ring[i] = 0u;
  }
  m->_count = 0u;
  m->_next = 0u;
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  const uint32_t window = (uint32_t)MOVAVG_WINDOW;

  /* Both bounds are enforced here, so no state can cause a trap. */
  uint32_t slot = m->_next % window;
  uint32_t count = m->_count < window ? m->_count + 1u : window;

  m->_ring[slot] = sample;
  m->_next = (slot + 1u) % window;
  m->_count = count;

  /* Until the window fills, the held samples are slots [0, count).
   * Eight uint32_t values cannot overflow a uint64_t. */
  uint64_t sum = 0u;
  for (uint32_t i = 0u; i < count; i++) {
    sum += m->_ring[i];
  }
  return (uint32_t)((sum / count) & UINT32_MAX);
}
