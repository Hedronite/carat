```c hhmm.h
#ifndef HHMM_H
#define HHMM_H

#include "calx.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

[[nodiscard]] hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes)
    CALX_PARSER CALX_TOTAL CALX_COST("alloc=0") CALX_CONCURRENCY("sequential");

#endif /* HHMM_H */
```

```c hhmm.c
/* hhmm.c: parse "HH:MM" into minutes since midnight. */
#include "hhmm.h"

#define HHMM_TEXT_LEN 5u

/* True when c is an ASCII digit '0'..'9'. */
static bool hhmm_is_digit(uint8_t c) {
  return c >= '0' && c <= '9';
}

/* Value of a byte already known to be a digit (0..9). */
static unsigned hhmm_digit_value(uint8_t c) {
  return (unsigned)(c - '0');
}

hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes) {
  const uint8_t *p = raw._bytes;
  if (p == NULL || raw._len != HHMM_TEXT_LEN) {
    return HHMM_BAD_LENGTH;
  }

  if (!hhmm_is_digit(p[0]) || !hhmm_is_digit(p[1]) || p[2] != ':' ||
      !hhmm_is_digit(p[3]) || !hhmm_is_digit(p[4])) {
    return HHMM_BAD_FORMAT;
  }

  /* Each digit is 0..9, so each pair is at most 99: no overflow. */
  unsigned hh = hhmm_digit_value(p[0]) * 10u + hhmm_digit_value(p[1]);
  unsigned mm = hhmm_digit_value(p[3]) * 10u + hhmm_digit_value(p[4]);

  if (hh > 23u || mm > 59u) {
    return HHMM_OUT_OF_RANGE;
  }

  /* hh <= 23 and mm <= 59, so the result is at most 1439: fits uint16_t. */
  *minutes = (uint16_t)(hh * 60u + mm);
  return HHMM_OK;
}
```
