#include "ringbuf.h"

static_assert(RINGBUF_CAPACITY == 64, "capacity is fixed by the datum");

void ringbuf_init(ringbuf *r) { *r = (ringbuf){0}; }

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* Both terms are below the capacity, so the sum cannot overflow. */
  uint32_t tail = ((r->_head % RINGBUF_CAPACITY) + r->_len) % RINGBUF_CAPACITY;
  r->_slots[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head % RINGBUF_CAPACITY;
  *out = r->_slots[head];
  r->_head = (head + 1u) % RINGBUF_CAPACITY;
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) { return r->_len; }
