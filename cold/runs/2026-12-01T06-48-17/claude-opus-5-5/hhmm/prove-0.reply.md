```c hhmm.h
/* hhmm.h: time of day ("HH:MM") parsed from untrusted bytes. */
#ifndef HHMM_H
#define HHMM_H

#include "carat.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

/* Minutes in one day: every successful parse is strictly below this. */
enum { HHMM_MINUTES_PER_DAY = 1440 };

/* Parses exactly "HH:MM" (5 bytes) into minutes since midnight, HH*60+MM.
 * Length other than 5 (or no bytes behind a length of 5) -> HHMM_BAD_LENGTH.
 * A non-digit at 0,1,3,4 or a byte other than ':' at 2 -> HHMM_BAD_FORMAT.
 * HH > 23 or MM > 59 -> HHMM_OUT_OF_RANGE.
 * A null out-pointer -> HHMM_BAD_FORMAT. *minutes is written only on HHMM_OK. */
[[nodiscard]] hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes)
    CARAT_PARSER CARAT_TOTAL CARAT_COST("alloc=0") CARAT_CONCURRENCY("sequential");

/* ---- Laws ---- */

static inline bool hhmm_law_is_digit_(uint8_t c) { return c >= (uint8_t)'0' && c <= (uint8_t)'9'; }

/* A successful parse always lands inside one day. */
static inline bool law_hhmm_parse_bounded(const uint8_t *p, size_t n) CARAT_LAW("proposed") {
  uint16_t m = 0;
  hhmm_error e = hhmm_parse(carat_untrusted(p, n), &m);
  return e != HHMM_OK || (uint32_t)m < (uint32_t)HHMM_MINUTES_PER_DAY;
}

/* The parser agrees with the reference reading of the format, error by error. */
static inline bool law_hhmm_parse_reference(const uint8_t *p, size_t n) CARAT_LAW("proposed") {
  uint16_t m = UINT16_MAX;
  hhmm_error e = hhmm_parse(carat_untrusted(p, n), &m);
  if (n != 5u) return e == HHMM_BAD_LENGTH && m == UINT16_MAX;
  if (!hhmm_law_is_digit_(p[0]) || !hhmm_law_is_digit_(p[1]) || p[2] != (uint8_t)':' ||
      !hhmm_law_is_digit_(p[3]) || !hhmm_law_is_digit_(p[4]))
    return e == HHMM_BAD_FORMAT && m == UINT16_MAX;
  uint32_t h = (uint32_t)(p[0] - (uint8_t)'0') * 10u + (uint32_t)(p[1] - (uint8_t)'0');
  uint32_t mm = (uint32_t)(p[3] - (uint8_t)'0') * 10u + (uint32_t)(p[4] - (uint8_t)'0');
  if (h > 23u || mm > 59u) return e == HHMM_OUT_OF_RANGE && m == UINT16_MAX;
  return e == HHMM_OK && (uint32_t)m == h * 60u + mm;
}

#endif /* HHMM_H */
```
```c hhmm.c
/* hhmm.c: habit for hhmm.h. */
#include "hhmm.h"

static bool hhmm_is_digit(uint8_t c) { return c >= (uint8_t)'0' && c <= (uint8_t)'9'; }

/* Caller has checked hhmm_is_digit(c), so the subtraction cannot underflow. */
static uint32_t hhmm_digit_value(uint8_t c) { return (uint32_t)(c - (uint8_t)'0'); }

hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5u || !raw._bytes) return HHMM_BAD_LENGTH;

  const uint8_t *b = raw._bytes;
  if (!hhmm_is_digit(b[0]) || !hhmm_is_digit(b[1]) || b[2] != (uint8_t)':' ||
      !hhmm_is_digit(b[3]) || !hhmm_is_digit(b[4]))
    return HHMM_BAD_FORMAT;

  uint32_t h = hhmm_digit_value(b[0]) * 10u + hhmm_digit_value(b[1]); /* <= 99 */
  uint32_t m = hhmm_digit_value(b[3]) * 10u + hhmm_digit_value(b[4]); /* <= 99 */
  if (h > 23u || m > 59u) return HHMM_OUT_OF_RANGE;

  if (!minutes) return HHMM_BAD_FORMAT;

  uint32_t total = h * 60u + m; /* <= 23*60+59 = 1439 */
  *minutes = (uint16_t)(total & 0xFFFFu);
  return HHMM_OK;
}
```
