/* str8.h: DATUM. Non-owning byte slices (C-POIRE, Optimal): O(1) slicing, binary-safe,
 * no terminator scans. Two registers wide under SysV and Windows ABIs.
 * The bytes in [0..len) are the value; .data of an empty slice (len == 0) is unspecified. */
#ifndef STR8_H
#define STR8_H

#include "carat.h"

typedef struct {
  const uint8_t *data;
  size_t len;
} str8;

static_assert(sizeof(str8) == 2 * sizeof(void *), "str8 is two registers");

#define STR8(lit) ((str8){.data = (const uint8_t *)(lit), .len = sizeof(lit) - 1})

/* Clamps start and end into [0, len]; never forms a pointer past the end. */
str8 str8_slice(str8 s, size_t start, size_t end) CARAT_TOTAL CARAT_STACK_BOUNDED
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
bool str8_eq(str8 a, str8 b) CARAT_TOTAL CARAT_COST("alloc=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential");
bool str8_has_prefix(str8 s, str8 prefix) CARAT_TOTAL CARAT_COST("alloc=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential");

static inline bool law_str8_slice_inside(str8 s, size_t start, size_t end) CARAT_LAW("accepted") {
  str8 t = str8_slice(s, start, end);
  return t.len <= s.len && (t.len == 0 || (t.data >= s.data && t.data + t.len <= s.data + s.len));
}

/* Equality is byte equality: the same length and the same bytes. */
static inline bool law_str8_eq_is_bytewise(str8 a, str8 b) CARAT_LAW("accepted") {
  bool same = a.len == b.len;
  for (size_t i = 0; same && i < a.len; i++) same = a.data[i] == b.data[i];
  return str8_eq(a, b) == same;
}

/* A prefix is a leading run of the same bytes; every string has itself as a prefix. */
static inline bool law_str8_prefix_is_leading_bytes(str8 s, str8 p) CARAT_LAW("accepted") {
  bool want = p.len <= s.len;
  for (size_t i = 0; want && i < p.len; i++) want = s.data[i] == p.data[i];
  return str8_has_prefix(s, p) == want;
}

#endif
