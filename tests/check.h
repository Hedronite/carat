/* tests/check.h: the whole test framework. A test file is a main() that
 * returns 0; CHECK reports file:line and fails the test. */
#ifndef CHECK_H
#define CHECK_H
#include <stdio.h>
static int check_failures_;
#define CHECK(c)                                                                                   \
  do {                                                                                             \
    if (!(c)) {                                                                                    \
      fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #c);                        \
      check_failures_++;                                                                           \
    }                                                                                              \
  } while (0)
#define CHECK_DONE()                                                                               \
  (printf("%s: %s\n", __FILE__, check_failures_ ? "FAIL" : "ok"), check_failures_ != 0)
#endif
