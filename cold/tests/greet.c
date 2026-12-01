#include "greet.h"
int main(void) {
  carat_cap_out out = carat_grant_out();
  greet_line(out, "ada", 3);
  greet_line(out, "", 0);
  greet_line(out, "grace hopper!", 5);
  return 0;
}
