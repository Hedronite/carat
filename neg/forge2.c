#include "forge2.h"

void forge2_void_detour(void *p) {
  carat_cap_out *o = p; /* no cast written: C converts void* implicitly */
  carat_out_write(*o, "x", 1);
}

struct fake {
  int fd;
};
typedef void (*write_fn)(struct fake, const char *, size_t);
void forge2_fnptr(void) {
  write_fn w = (write_fn)(void (*)(void))carat_out_write;
  w((struct fake){1}, "x", 1);
}
