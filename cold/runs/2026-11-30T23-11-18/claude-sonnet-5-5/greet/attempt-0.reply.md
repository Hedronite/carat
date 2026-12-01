```c greet.h
#ifndef GREET_H
#define GREET_H

#include "calx.h"
#include "calx_cap.h"

/* Writes "hello, ", then exactly the first len bytes of name, then "\n".
 * name must have at least len readable bytes; nothing past them is read. */
void greet_line(calx_cap_out out, const char *name, size_t len) CALX_USES("out")
    CALX_CONCURRENCY("sequential");

#endif /* GREET_H */
```

```c greet.c
#include "greet.h"

void greet_line(calx_cap_out out, const char *name, size_t len) {
  static const char prefix[] = "hello, ";
  static const char newline[] = "\n";

  calx_out_write(out, prefix, sizeof prefix - 1u);
  if (len > 0u) {
    calx_out_write(out, name, len);
  }
  calx_out_write(out, newline, sizeof newline - 1u);
}
```
