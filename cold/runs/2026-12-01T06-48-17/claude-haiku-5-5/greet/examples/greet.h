#ifndef GREET_H
#define GREET_H

#include "carat.h"
#include "carat_cap.h"

void greet_line(carat_cap_out out, const char *name, size_t len) CARAT_USES("out")
    CARAT_CONCURRENCY("sequential");

#endif /* GREET_H */
