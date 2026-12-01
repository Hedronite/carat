/* greet.h: write a greeting through the out capability. */
#ifndef GREET_H
#define GREET_H

#include "carat.h"
#include "carat_cap.h"

#include <stddef.h>

/* Writes exactly "hello, ", then the first len bytes of name, then "\n".
 * Never reads name past len bytes; name need not be NUL-terminated. */
void greet_line(carat_cap_out out, const char *name, size_t len) CARAT_USES("out")
    CARAT_CONCURRENCY("sequential");

#endif /* GREET_H */
