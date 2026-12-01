/* F9 lives in its own file: it does not include carat_cap.h, so nothing
 * compares its prototype with the real one. C links by name only. */
#include <stddef.h>
struct fake {
  int fd;
};
void carat_out_write(struct fake o, const char *s, size_t n);
void forge2b_redeclare(void);
void forge2b_redeclare(void) { carat_out_write((struct fake){1}, "x", 1); }
