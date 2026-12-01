#ifndef GREET_H
#define GREET_H

#include "carat.h"
#include "carat_cap.h"

/* Writes "hello, ", then exactly the len bytes at name, then "\n" to out.
 * name need not be NUL-terminated and is never read past len.
 * name may be nullptr only when len is 0. */
void greet_line(carat_cap_out out, const char *name, size_t len)
    CARAT_USES("out") CARAT_CONCURRENCY("sequential");

#endif /* GREET_H */
