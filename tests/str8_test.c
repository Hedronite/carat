#include "check.h"
#include "str8.h"
int main(void) {
  str8 s = STR8("hello, world");
  CHECK(str8_eq(str8_slice(s, 0, 5), STR8("hello")));
  CHECK(str8_eq(str8_slice(s, 7, 99), STR8("world")));
  CHECK(str8_slice(s, 99, 100).len == 0);
  CHECK(str8_slice(s, 5, 2).len == 0);
  CHECK(str8_has_prefix(s, STR8("hell")) && !str8_has_prefix(s, STR8("world")));
  CHECK(!str8_has_prefix(STR8("he"), STR8("hello")));
  CHECK(str8_has_prefix(s, s)); /* a string is its own prefix */
  str8 empty = {0};
  CHECK(str8_eq(empty, STR8("")) && str8_slice(empty, 0, 3).len == 0);
  CHECK(law_str8_slice_inside(s, 3, 8));
  return CHECK_DONE();
}
