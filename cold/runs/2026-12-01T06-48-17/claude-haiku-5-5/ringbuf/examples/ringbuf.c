#include "ringbuf.h"

void ringbuf_init(ringbuf *r) {
  r->_head = (uint8_t)0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= (uint32_t)RINGBUF_CAPACITY) {
    return false;
  }
  uint32_t tail = ((uint32_t)r->_head + r->_len) % (uint32_t)RINGBUF_CAPACITY;
  r->_slots[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (out == nullptr || r->_len == 0u) {
    return false;
  }
  *out = r->_slots[r->_head % (uint32_t)RINGBUF_CAPACITY];
  r->_head = (uint8_t)(((uint32_t)r->_head + 1u) % (uint32_t)RINGBUF_CAPACITY);
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
