#include "ringbuf.h"

/* Reduces any index into [0, RINGBUF_CAPACITY); the capacity is a power of two. */
static uint32_t slot(uint32_t i) {
  return i & ((uint32_t)RINGBUF_CAPACITY - UINT32_C(1));
}

void ringbuf_init(ringbuf *r) {
  *r = (ringbuf){0};
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= (uint32_t)RINGBUF_CAPACITY) {
    return false;
  }
  /* Both operands are below the capacity here, so the sum cannot overflow. */
  uint32_t tail = slot(slot(r->_head) + slot(r->_len));
  r->_items[tail] = v;
  r->_len += UINT32_C(1);
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == UINT32_C(0)) {
    return false;
  }
  uint32_t head = slot(r->_head);
  *out = r->_items[head];
  r->_head = slot(head + UINT32_C(1));
  r->_len -= UINT32_C(1);
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return r->_len;
}
