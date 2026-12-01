/* greet.c: habit for greet.h. */
#include "greet.h"

static const char greet_prefix_[] = "hello, ";
static const char greet_suffix_[] = "\n";

void greet_line(carat_cap_out out, const char *name, size_t len) {
  carat_out_write(out, greet_prefix_, sizeof greet_prefix_ - 1u);
  if (name != nullptr && len > 0u) {
    carat_out_write(out, name, len);
  }
  carat_out_write(out, greet_suffix_, sizeof greet_suffix_ - 1u);
}
