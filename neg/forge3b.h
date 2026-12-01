/* forge3b.h: forged prototype of another module's function placed in a datum header. */
#ifndef FORGE3B_H
#define FORGE3B_H
#include <stddef.h>
struct forge3b_fake {
  int fd;
};
void carat_out_write(struct forge3b_fake o, const char *s, size_t n);
void forge3b_go(void);
#endif
