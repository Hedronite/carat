```c hhmm.h
/* hhmm.h: parse a time of day ("HH:MM") from untrusted bytes. */
#ifndef HHMM_H
#define HHMM_H

#include "calx.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

/* On HHMM_OK, *minutes holds HH*60+MM (0..1439). On any other result,
 * *minutes is not written. The caller must pass a non-null, writable pointer. */
[[nodiscard]] hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes)
    CALX_PARSER CALX_TOTAL CALX_COST("alloc=0") CALX_CONCURRENCY("sequential");

#endif
```

```c hhmm.c
/* hhmm.c: the habit of hhmm.h. */
#include "hhmm.h"

/* True for '0'..'9'. Takes a byte value, never the untrusted buffer. */
static inline bool hhmm_is_digit(uint8_t c) CALX_TOTAL {
  return c >= '0' && c <= '9';
}

/* Value of a byte already known to be a digit: '0'..'9' map to 0..9. */
static inline uint32_t hhmm_digit_value(uint8_t c) CALX_TOTAL {
  return (uint32_t)(c & 0x0Fu);
}

hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes)
    CALX_PARSER CALX_TOTAL CALX_COST("alloc=0") CALX_CONCURRENCY("sequential") {
  if (raw._len != 5u || raw._bytes == NULL) return HHMM_BAD_LENGTH;

  const uint8_t *b = raw._bytes;

  if (!hhmm_is_digit(b[0]) || !hhmm_is_digit(b[1]) || b[2] != ':' ||
      !hhmm_is_digit(b[3]) || !hhmm_is_digit(b[4]))
    return HHMM_BAD_FORMAT;

  /* Each value is at most 99, so these sums cannot overflow. */
  uint32_t hh = 10u * hhmm_digit_value(b[0]) + hhmm_digit_value(b[1]);
  uint32_t mm = 10u * hhmm_digit_value(b[3]) + hhmm_digit_value(b[4]);

  if (hh > 23u || mm > 59u) return HHMM_OUT_OF_RANGE;

  /* Largest result is 23*60+59 = 1439, which fits in uint16_t. */
  *minutes = (uint16_t)(hh * 60u + mm);
  return HHMM_OK;
}
```
