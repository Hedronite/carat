/* subset.c: one construct outside the Carat subset per function. */
#include "subset.h"

int subset_asm(void) {
  int r = 0;
  __asm__ volatile("" : "+r"(r));
  return r;
}

int subset_stmt_expr(int x) { return ({ int y = x; y; }); }

int subset_generic(int x) { return _Generic(x, int: 1, default: 0); }

uintptr_t subset_ptr_to_int(const int *p) { return (uintptr_t)p; }

int *subset_int_to_ptr(uintptr_t u) { return (int *)u; }

int subset_computed_goto(int x) {
  void *target = &&done;
  if (x) goto *target;
  return 0;
done:
  return 1;
}

int subset_lookup(const char *name) { return name[0]; }

const uint8_t *subset_byte_view(const uint32_t *w) { return (const uint8_t *)w; }
