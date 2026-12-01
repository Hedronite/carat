#include <string.h>
#include <unistd.h>

#include "carat_cap.h"
#include "check.h"

/* Tests may build a capability over a pipe: the laws layer checks modules,
 * not tests, and this is the only way to read back what a capability wrote. */
static size_t drain(int fd, char *buf, size_t cap) {
  ssize_t n = read(fd, buf, cap);
  return n > 0 ? (size_t)n : 0;
}

int main(void) {
  carat_cap_clock c = carat_grant_clock();
  carat_instant a = carat_clock_now(c), b = carat_clock_now(c);
  CHECK(carat_instant_valid(a) && carat_instant_valid(b));
  CHECK(carat_since(b, a).sec < 5);
  CHECK(carat_since(a, b).sec == 0);

  int fds[2];
  CHECK(pipe(fds) == 0);
  carat_cap_out o = {._fd = fds[1]};
  char buf[256];
  carat_out_write(o, "cap-out\n", 8);
  CHECK(drain(fds[0], buf, sizeof buf) == 8 && memcmp(buf, "cap-out\n", 8) == 0);
  carat_out_u64(o, "n=", 42);
  CHECK(drain(fds[0], buf, sizeof buf) == 5 && memcmp(buf, "n=42\n", 5) == 0);
  char label[95];
  memset(label, 'x', 93);
  label[93] = '=';
  label[94] = 0;
  carat_out_u64(o, label, 7); /* 94 + "7" + "\n" = 96 bytes: truncated to 95 */
  CHECK(drain(fds[0], buf, sizeof buf) == 95 && buf[94] == '7');
  carat_out_write(carat_grant_out(), "", 0);
  close(fds[0]);
  close(fds[1]);
  return CHECK_DONE();
}
