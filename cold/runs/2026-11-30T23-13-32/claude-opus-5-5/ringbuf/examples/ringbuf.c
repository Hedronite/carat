/* ringbuf.c: the habit. */
#include "ringbuf.h"

#define RINGBUF_MASK_ (RINGBUF_CAPACITY - 1u)

void ringbuf_init(ringbuf *r) {
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* head < 64 after the mask and _len < 64 here, so the sum is < 128: no overflow. */
  uint32_t head = r->_head & RINGBUF_MASK_;
  uint32_t idx = (head + r->_len) & RINGBUF_MASK_;
  r->_buf[idx] = v;
  r->_len += 1u; /* _len < 64 here: no overflow. */
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head & RINGBUF_MASK_;
  *out = r->_buf[head];
  /* head < 64, so head + 1 <= 64: no overflow. */
  r->_head = (head + 1u) & RINGBUF_MASK_;
  r->_len -= 1u; /* _len > 0 here: no underflow. */
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
