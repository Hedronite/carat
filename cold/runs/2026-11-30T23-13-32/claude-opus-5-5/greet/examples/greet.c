#include "greet.h"

static const char greet_prefix_[] = "hello, ";
static const char greet_newline_[] = "\n";

void greet_line(calx_cap_out out, const char *name, size_t len) {
  calx_out_write(out, greet_prefix_, sizeof greet_prefix_ - 1u);
  if (len > 0u) {
    calx_out_write(out, name, len);
  }
  calx_out_write(out, greet_newline_, sizeof greet_newline_ - 1u);
}
