/* subset.h: constructs outside the Carat subset. Each must be refused. */
#ifndef SUBSET_H
#define SUBSET_H
#include "carat.h"
#define SUBSET_PICK(x) ((x) ? subset_asm() : 0)
#define SUBSET_BUMP(x) ((x)++)
#define SUBSET_NAME(x) subset_lookup(#x)
#define SUBSET_SUM(a, b) ((a) + (b))
#define SUBSET_VIEW(p, n) ((str8_like){.ptr = (p), .len = (n)})
typedef struct {
  const uint8_t *ptr;
  size_t len;
} str8_like;
int subset_asm(void);
int subset_stmt_expr(int x);
int subset_generic(int x);
uintptr_t subset_ptr_to_int(const int *p);
int *subset_int_to_ptr(uintptr_t u);
int subset_computed_goto(int x);
int subset_lookup(const char *name);
const uint8_t *subset_byte_view(const uint32_t *w); /* the control: a byte view is allowed */
#endif
