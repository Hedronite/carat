```c hhmm.h
#ifndef HHMM_H
#define HHMM_H

#include "carat.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

/* Parses exactly "HH:MM" into minutes since midnight.
 * Checks length, then format, then range.
 * *minutes is written only when the result is HHMM_OK. */
[[nodiscard]] hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes)
    CARAT_PARSER CARAT_TOTAL CARAT_COST("alloc=0") CARAT_CONCURRENCY("sequential");

/* Every length other than 5 is refused and leaves the output alone. */
static inline bool law_hhmm_bad_length(size_t n, uint16_t before) CARAT_LAW("proposed") {
  const uint8_t text[5] = {'0', '0', ':', '0', '0'};
  uint16_t minutes = before;
  if (n == 5) return true;
  hhmm_error got = hhmm_parse(carat_untrusted(text, n), &minutes);
  return got == HHMM_BAD_LENGTH && minutes == before;
}

/* Fixes the result and the output for every 5-byte input. */
static inline bool law_hhmm_five_bytes(uint8_t h1, uint8_t h0, uint8_t sep, uint8_t m1,
                                       uint8_t m0, uint16_t before) CARAT_LAW("proposed") {
  const uint8_t text[5] = {h1, h0, sep, m1, m0};
  uint16_t minutes = before;
  hhmm_error got = hhmm_parse(carat_untrusted(text, 5), &minutes);

  bool formed = h1 >= '0' && h1 <= '9' && h0 >= '0' && h0 <= '9' && sep == ':' &&
                m1 >= '0' && m1 <= '9' && m0 >= '0' && m0 <= '9';
  if (!formed) return got == HHMM_BAD_FORMAT && minutes == before;

  uint32_t hours = (uint32_t)(h1 - '0') * 10u + (uint32_t)(h0 - '0');
  uint32_t mins = (uint32_t)(m1 - '0') * 10u + (uint32_t)(m0 - '0');
  if (hours > 23u || mins > 59u) return got == HHMM_OUT_OF_RANGE && minutes == before;

  return got == HHMM_OK && (uint32_t)minutes == hours * 60u + mins;
}

#endif /* HHMM_H */
```

```c hhmm.c
#include "hhmm.h"

static bool is_digit(uint8_t c) { return c >= '0' && c <= '9'; }

/* Both arguments must already be ASCII digits. */
static uint32_t two_digits(uint8_t tens, uint8_t ones) {
  return (uint32_t)(tens - '0') * 10u + (uint32_t)(ones - '0');
}

hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5) return HHMM_BAD_LENGTH;

  const uint8_t h1 = raw._bytes[0];
  const uint8_t h0 = raw._bytes[1];
  const uint8_t sep = raw._bytes[2];
  const uint8_t m1 = raw._bytes[3];
  const uint8_t m0 = raw._bytes[4];

  if (!is_digit(h1) || !is_digit(h0) || sep != ':' || !is_digit(m1) || !is_digit(m0))
    return HHMM_BAD_FORMAT;

  const uint32_t hours = two_digits(h1, h0);
  const uint32_t mins = two_digits(m1, m0);
  if (hours > 23u || mins > 59u) return HHMM_OUT_OF_RANGE;

  *minutes = (uint16_t)(hours * 60u + mins);
  return HHMM_OK;
}
```
