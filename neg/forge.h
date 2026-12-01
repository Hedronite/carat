/* forge.h: attacks on the capability and label model. Each must be caught. */
#ifndef FORGE_H
#define FORGE_H
#include "carat.h"
#include "carat_cap.h"
void forge_designated(void);                    /* F1 {._fd = 2} */
void forge_positional(void);                    /* F2 {2} */
void forge_memset(void);                        /* F3 memset a capability */
void forge_cast(int *p);                        /* F4 cast an int* to a capability */
size_t forge_launder(carat_untrusted_bytes raw); /* F5 read the label through a cast */
size_t forge_union(carat_untrusted_bytes raw);   /* F6 read the label through a union */
#endif
