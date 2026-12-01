/* ringbuf.c: the habit. */
#include "ringbuf.h"

/* RINGBUF_CAPACITY is 64, a power of two: indices wrap by masking. */
static const uint32_t k_cap = (uint32_t)RINGBUF_CAPACITY;
static const uint32_t k_mask = (uint32_t)RINGBUF_CAPACITY - 1u;

void ringbuf_init(ringbuf *r) {
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= k_cap) return false;
  /* head & k_mask <= 63 and len <= 63 here: the sum cannot overflow. */
  uint32_t tail = ((r->_head & k_mask) + r->_len) & k_mask;
  r->_data[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head & k_mask;
  *out = r->_data[head];
  r->_head = (head + 1u) & k_mask;
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
