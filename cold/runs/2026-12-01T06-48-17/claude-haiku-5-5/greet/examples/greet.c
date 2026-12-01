#include "greet.h"

void greet_line(carat_cap_out out, const char *name, size_t len) {
  static const char prefix[] = "hello, ";
  static const char newline[] = "\n";
  carat_out_write(out, prefix, sizeof prefix - 1);
  carat_out_write(out, name, len);
  carat_out_write(out, newline, sizeof newline - 1);
}
