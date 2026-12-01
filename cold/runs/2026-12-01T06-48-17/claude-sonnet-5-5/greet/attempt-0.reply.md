```c greet.h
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
```

```c greet.c
#include "greet.h"

void greet_line(carat_cap_out out, const char *name, size_t len) {
  static constexpr char prefix[] = "hello, ";
  static constexpr char suffix[] = "\n";

  carat_out_write(out, prefix, sizeof prefix - 1);
  if (len > 0) {
    carat_out_write(out, name, len);
  }
  carat_out_write(out, suffix, sizeof suffix - 1);
}
```
