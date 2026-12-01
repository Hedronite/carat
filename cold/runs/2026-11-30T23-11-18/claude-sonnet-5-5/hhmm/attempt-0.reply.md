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

/* Parses exactly "HH:MM" into minutes since midnight (0..1439).
 * *minutes is written only when the result is HHMM_OK. */
[[nodiscard]] hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes)
    CALX_PARSER CALX_TOTAL CALX_COST("alloc=0") CALX_CONCURRENCY("sequential");

#endif /* HHMM_H */
```

```c hhmm.c
#include "hhmm.h"

static bool is_digit(uint8_t c) CALX_TOTAL {
  return c >= (uint8_t)'0' && c <= (uint8_t)'9';
}

hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5u) return HHMM_BAD_LENGTH;

  const uint8_t h1 = raw._bytes[0];
  const uint8_t h0 = raw._bytes[1];
  const uint8_t sep = raw._bytes[2];
  const uint8_t m1 = raw._bytes[3];
  const uint8_t m0 = raw._bytes[4];

  if (!is_digit(h1) || !is_digit(h0) || sep != (uint8_t)':' || !is_digit(m1) || !is_digit(m0))
    return HHMM_BAD_FORMAT;

  /* Each byte is a digit here, so no subtraction can underflow. */
  const uint32_t zero = (uint32_t)'0';
  const uint32_t hh = ((uint32_t)h1 - zero) * 10u + ((uint32_t)h0 - zero);
  const uint32_t mm = ((uint32_t)m1 - zero) * 10u + ((uint32_t)m0 - zero);

  if (hh > 23u || mm > 59u) return HHMM_OUT_OF_RANGE;

  *minutes = (uint16_t)(hh * 60u + mm);
  return HHMM_OK;
}
```
