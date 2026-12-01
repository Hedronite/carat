```c greet.h
#ifndef GREET_H
#define GREET_H

#include "calx.h"
#include "calx_cap.h"

void greet_line(calx_cap_out out, const char *name, size_t len) CALX_USES("out") CALX_CONCURRENCY("sequential");

#endif /* GREET_H */
```

```c greet.c
#include "greet.h"

void greet_line(calx_cap_out out, const char *name, size_t len) {
  calx_out_write(out, "hello, ", sizeof("hello, ") - 1);
  calx_out_write(out, name, len);
  calx_out_write(out, "\n", sizeof("\n") - 1);
}
```
