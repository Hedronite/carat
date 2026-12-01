#include "ringbuf.h"

void ringbuf_init(ringbuf *r) {
  r->_head = 0;
  r->_len = 0;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) {
    return false;
  }
  size_t tail = r->_head + r->_len;
  if (tail >= RINGBUF_CAPACITY) {
    tail -= RINGBUF_CAPACITY;
  }
  r->_slot[tail] = v;
  r->_len += 1;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0) {
    return false;
  }
  *out = r->_slot[r->_head];
  size_t next = r->_head + 1;
  if (next >= RINGBUF_CAPACITY) {
    next = 0;
  }
  r->_head = next;
  r->_len -= 1;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return r->_len;
}
