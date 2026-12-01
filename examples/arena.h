/* arena.h: DATUM. A linear bump arena over caller-owned storage (C-POIRE, Performant).
 * One lifetime, one reset; no per-object free, so no double free and no leak
 * inside the arena's lifetime. */
#ifndef ARENA_H
#define ARENA_H

#include <stdalign.h>
#include <stdckdint.h>

#include "carat.h"

typedef struct {
  uint8_t *_base;
  size_t _cap;
  size_t _offset;
} arena;

/* Storage is the caller's; the arena never allocates. */
void arena_init(arena *a, uint8_t *storage, size_t cap)
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
/* Zeroed memory, or nullptr when it does not fit or align is not a power of two. */
[[nodiscard]] void *arena_alloc(arena *a, size_t size, size_t align) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;
/* count * elem_size, checked (C-POIRE CC-08: ckd_mul before every size). */
[[nodiscard]] void *arena_alloc_array(arena *a, size_t count, size_t elem_size,
                                      size_t align) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;
void arena_reset(arena *a) CARAT_TOTAL CARAT_CONCURRENCY("sequential");
size_t arena_used(const arena *a) CARAT_OBSERVER CARAT_TOTAL;
size_t arena_cap(const arena *a) CARAT_OBSERVER CARAT_TOTAL;

#define ARENA_PUSH_ARRAY(a, T, n) ((T *)arena_alloc_array((a), (size_t)(n), sizeof(T), alignof(T)))

/* Every reachable arena: initialised over real storage, then one allocation. */
static inline void arena_generate(arena *a, uint8_t *storage, size_t cap, size_t size,
                                  size_t align) CARAT_GENERATOR {
  arena_init(a, storage, cap);
  (void)arena_alloc(a, size, align);
}

/* A block that is handed out is accounted for: used grows by at least its size. */
static inline bool law_arena_alloc_advances(arena a, size_t size, size_t align)
    CARAT_LAW("proposed") {
  size_t before = arena_used(&a);
  void *p = arena_alloc(&a, size, align);
  return p == nullptr ? arena_used(&a) == before : arena_used(&a) >= before + size;
}

static inline bool arena_invariant(const arena *a) CARAT_INVARIANT {
  return arena_used(a) <= arena_cap(a);
}

/* An allocation succeeds exactly when align is a power of two and the block,
 * placed at the first offset at or after the used mark that is a multiple of
 * align, fits. Alignment is relative to the storage: storage passed to
 * arena_init must itself be aligned to the largest align a caller asks for. */
static inline bool law_arena_alloc_exact(arena a, size_t size, size_t align) CARAT_LAW("proposed") {
  size_t used = arena_used(&a), cap = arena_cap(&a), start = 0;
  bool fits = align != 0 && (align & (align - 1)) == 0 && !ckd_add(&start, used, align - 1);
  if (fits) {
    start &= ~(align - 1);
    fits = start <= cap && size <= cap - start;
  }
  void *p = arena_alloc(&a, size, align);
  return fits ? p != nullptr && arena_used(&a) == start + size
              : p == nullptr && arena_used(&a) == used;
}

#endif
