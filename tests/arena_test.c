#include "arena.h"
#include "check.h"
int main(void) {
  alignas(16) static uint8_t mem[256];
  arena a;
  arena_init(&a, mem, sizeof mem);
  uint32_t *xs = ARENA_PUSH_ARRAY(&a, uint32_t, 10);
  CHECK(xs != nullptr && xs[0] == 0 && xs[9] == 0);
  CHECK((uint8_t *)xs >= mem && (uint8_t *)(xs + 10) <= mem + sizeof mem); /* inside the storage */
  CHECK(arena_used(&a) == 40);
  uint8_t *c = arena_alloc(&a, 1, 1);
  CHECK(c != nullptr);
  uint64_t *w = ARENA_PUSH_ARRAY(&a, uint64_t, 2);
  CHECK(w != nullptr && ((uintptr_t)w & 7u) == 0); /* realigned past the byte */
  CHECK(c == mem + 40 &&
        (uint8_t *)w == mem + 48); /* each block where the offset says, inside the storage */
  CHECK(arena_alloc(&a, 1, 3) == nullptr); /* align not a power of two */
  CHECK(arena_alloc(&a, 1, 0) == nullptr);
  CHECK(arena_alloc(&a, 1000, 1) == nullptr);                  /* does not fit */
  CHECK(arena_alloc_array(&a, SIZE_MAX / 2, 4, 4) == nullptr); /* count * size overflows */
  CHECK(arena_invariant(&a));
  arena_reset(&a);
  CHECK(arena_alloc(&a, 200, 1) != nullptr);
  CHECK(arena_alloc(&a, 57, 1) == nullptr); /* 56 bytes remain: one too many */
  CHECK(arena_alloc(&a, 56, 1) != nullptr); /* exact fit */
  CHECK(arena_alloc(&a, 0, 1) != nullptr);  /* a zero-size block at the very end */
  CHECK(arena_used(&a) == 256);
  arena_reset(&a);
  CHECK(arena_used(&a) == 0 && arena_cap(&a) == 256);
  arena_init(&a, nullptr, 64);
  CHECK(arena_alloc(&a, 1, 1) == nullptr && arena_cap(&a) == 0);
  return CHECK_DONE();
}
