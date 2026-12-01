/* ringbuf.c: the habit of ringbuf. Capacity is a power of two, so the
 * circular index is a mask rather than a modulus. Every index is masked
 * before use, so no access or sum depends on the stored _head being in range. */
#include "ringbuf.h"

#define RINGBUF_MASK (RINGBUF_CAPACITY - 1u)

void ringbuf_init(ringbuf *r) {
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* _len < 64 here (guard above), and the masked head is < 64, so the sum cannot overflow. */
  uint32_t tail = ((r->_head & RINGBUF_MASK) + r->_len) & RINGBUF_MASK;
  r->_buf[tail] = v;
  r->_len += 1u; /* guarded: _len < 64 */
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  *out = r->_buf[r->_head & RINGBUF_MASK];
  r->_head = ((r->_head & RINGBUF_MASK) + 1u) & RINGBUF_MASK; /* masked sum is <= 64, cannot overflow */
  r->_len -= 1u; /* guarded: _len > 0 */
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
