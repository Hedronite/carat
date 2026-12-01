/* arena.c: HABIT. */
#include "arena.h"

#include <string.h>

void arena_init(arena *a, uint8_t *storage, size_t cap) {
  *a = (arena){._base = storage, ._cap = storage ? cap : 0, ._offset = 0};
}

void *arena_alloc(arena *a, size_t size, size_t align) {
  if (align == 0 || (align & (align - 1)) != 0) return nullptr;
  size_t aligned = 0;
  if (ckd_add(&aligned, a->_offset, align - 1)) return nullptr;
  aligned &= ~(align - 1);
  if (aligned > a->_cap || size > a->_cap - aligned) return nullptr;
  uint8_t *p = a->_base + aligned;
  a->_offset = aligned + size;
  return memset(p, 0, size);
}

void *arena_alloc_array(arena *a, size_t count, size_t elem_size, size_t align) {
  size_t bytes = 0;
  if (ckd_mul(&bytes, count, elem_size)) return nullptr;
  return arena_alloc(a, bytes, align);
}

void arena_reset(arena *a) { a->_offset = 0; }
size_t arena_used(const arena *a) { return a->_offset; }
size_t arena_cap(const arena *a) { return a->_cap; }
