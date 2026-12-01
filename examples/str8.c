/* str8.c: HABIT. */
#include "str8.h"

#include <string.h>

str8 str8_slice(str8 s, size_t start, size_t end) {
  if (start > s.len) start = s.len;
  if (end > s.len) end = s.len;
  if (end < start) end = start;
  return (str8){.data = s.len ? s.data + start : s.data, .len = end - start};
}

bool str8_eq(str8 a, str8 b) {
  return a.len == b.len && (a.len == 0 || memcmp(a.data, b.data, a.len) == 0);
}

bool str8_has_prefix(str8 s, str8 prefix) {
  return prefix.len <= s.len && str8_eq(str8_slice(s, 0, prefix.len), prefix);
}
