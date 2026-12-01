```c
/* hhmm.h: the datum. Parse a time of day "HH:MM" from untrusted bytes. */
#ifndef HHMM_H
#define HHMM_H

#include "calx.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

/* Parses exactly "HH:MM" (5 bytes).
 *   length != 5                                  -> HHMM_BAD_LENGTH
 *   non-digit at 0,1,3,4 or byte != ':' at 2     -> HHMM_BAD_FORMAT
 *   HH > 23 or MM > 59                           -> HHMM_OUT_OF_RANGE
 * On HHMM_OK writes HH*60+MM (0..1439) to *minutes; otherwise *minutes is
 * left untouched. A NULL minutes is accepted and nothing is written. */
[[nodiscard]] hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes)
    CALX_PARSER CALX_TOTAL CALX_COST("alloc=0") CALX_CONCURRENCY("sequential");

#endif /* HHMM_H */
```

```c
/* hhmm.c: the habit. */
#include "hhmm.h"

static inline bool hhmm_is_digit_(uint8_t b) { return b >= (uint8_t)'0' && b <= (uint8_t)'9'; }

/* Precondition: hhmm_is_digit_(b). Result is in 0..9; no trap. */
static inline uint32_t hhmm_digit_value_(uint8_t b) { return (uint32_t)b - (uint32_t)'0'; }

hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5u) return HHMM_BAD_LENGTH;
  if (raw._bytes == NULL) return HHMM_BAD_LENGTH;

  const uint8_t *b = raw._bytes;

  if (!hhmm_is_digit_(b[0]) || !hhmm_is_digit_(b[1])) return HHMM_BAD_FORMAT;
  if (b[2] != (uint8_t)':') return HHMM_BAD_FORMAT;
  if (!hhmm_is_digit_(b[3]) || !hhmm_is_digit_(b[4])) return HHMM_BAD_FORMAT;

  /* Each digit is 0..9, so each value is at most 99: no overflow. */
  uint32_t hh = hhmm_digit_value_(b[0]) * 10u + hhmm_digit_value_(b[1]);
  uint32_t mm = hhmm_digit_value_(b[3]) * 10u + hhmm_digit_value_(b[4]);

  if (hh > 23u || mm > 59u) return HHMM_OUT_OF_RANGE;

  /* hh <= 23, mm <= 59: total <= 1439, fits in uint16_t. */
  uint32_t total = hh * 60u + mm;
  if (minutes != NULL) *minutes = (uint16_t)(total & 0xFFFFu);
  return HHMM_OK;
}
```
