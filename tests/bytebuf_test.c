#include "bytebuf.h"
#include "check.h"
int main(void) {
  bytebuf b = {0};
  CHECK(bytebuf_append(&b, STR8("abc")) == BYTEBUF_OK);
  CHECK(bytebuf_append(&b, STR8("")) == BYTEBUF_OK);
  for (int i = 0; i < 100; i++) CHECK(bytebuf_append(&b, STR8("0123456789")) == BYTEBUF_OK);
  CHECK(bytebuf_view(&b).len == 1003);
  CHECK(str8_has_prefix(bytebuf_view(&b), STR8("abc0123")));
  CHECK(bytebuf_reserve(&b, SIZE_MAX) == BYTEBUF_OVERFLOW);
  CHECK(bytebuf_view(&b).len == 1003); /* unchanged after a failed reserve */
  str8 parts[] = {STR8("a"), STR8("bb"), STR8("ccc")};
  bytebuf j = {0};
  CHECK(bytebuf_join(&j, parts, 3, STR8(", ")) == BYTEBUF_OK);
  CHECK(str8_eq(bytebuf_view(&j), STR8("a, bb, ccc")));
  CHECK(bytebuf_join(&j, parts, 0, STR8(",")) == BYTEBUF_OK && bytebuf_view(&j).len == 0);
  bytebuf_free(&j);
  bytebuf_free(&b);
  CHECK(bytebuf_view(&b).len == 0);
  return CHECK_DONE();
}
