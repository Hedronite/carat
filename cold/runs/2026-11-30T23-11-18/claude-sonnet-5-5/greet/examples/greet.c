#include "greet.h"

void greet_line(calx_cap_out out, const char *name, size_t len) {
  static const char prefix[] = "hello, ";
  static const char newline[] = "\n";

  calx_out_write(out, prefix, sizeof prefix - 1u);
  if (len > 0u) {
    calx_out_write(out, name, len);
  }
  calx_out_write(out, newline, sizeof newline - 1u);
}
