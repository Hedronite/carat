#include "greet.h"

void greet_line(calx_cap_out out, const char *name, size_t len) {
  static const char prefix[] = "hello, ";
  static const char suffix[] = "\n";

  calx_out_write(out, prefix, sizeof prefix - 1u);
  calx_out_write(out, name, len);
  calx_out_write(out, suffix, sizeof suffix - 1u);
}
