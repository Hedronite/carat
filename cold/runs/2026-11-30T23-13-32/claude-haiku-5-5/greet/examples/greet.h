#ifndef GREET_H
#define GREET_H

#include "calx.h"
#include "calx_cap.h"

void greet_line(calx_cap_out out, const char *name, size_t len) CALX_USES("out") CALX_CONCURRENCY("sequential");

#endif /* GREET_H */
