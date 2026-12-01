#include "greet.h"

void greet_line(carat_cap_out out, const char *name, size_t len) {
  static constexpr char prefix[] = "hello, ";
  static constexpr char suffix[] = "\n";

  carat_out_write(out, prefix, sizeof prefix - 1);
  if (len > 0) {
    carat_out_write(out, name, len);
  }
  carat_out_write(out, suffix, sizeof suffix - 1);
}
