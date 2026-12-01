```c hhmm.h
/* hhmm.h: parse a time of day, "HH:MM", from untrusted bytes. */
#ifndef HHMM_H
#define HHMM_H

#include "carat.h"

typedef enum {
  HHMM_OK = 0,
  HHMM_BAD_LENGTH,
  HHMM_BAD_FORMAT,
  HHMM_OUT_OF_RANGE
} hhmm_error;

[[nodiscard]] hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes)
    CARAT_PARSER CARAT_TOTAL CARAT_COST("alloc=0") CARAT_CONCURRENCY("sequential");

#endif /* HHMM_H */
```

```c hhmm.c
#include "hhmm.h"

#define HHMM_LEN UINT8_C(5)

static inline bool hhmm_is_digit(uint8_t c) { return c >= '0' && c <= '9'; }

static inline uint8_t hhmm_digit(uint8_t c) { return (uint8_t)(c - '0'); }

hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes) {
  /* Null bytes with a valid length are not a well-formed input. */
  if (raw._len != HHMM_LEN || raw._bytes == nullptr) return HHMM_BAD_LENGTH;

  const uint8_t *b = raw._bytes;

  if (!hhmm_is_digit(b[0]) || !hhmm_is_digit(b[1]) || b[2] != ':' || !hhmm_is_digit(b[3]) ||
      !hhmm_is_digit(b[4]))
    return HHMM_BAD_FORMAT;

  uint32_t hh = (uint32_t)hhmm_digit(b[0]) * 10u + (uint32_t)hhmm_digit(b[1]);
  uint32_t mm = (uint32_t)hhmm_digit(b[3]) * 10u + (uint32_t)hhmm_digit(b[4]);

  if (hh > 23u || mm > 59u) return HHMM_OUT_OF_RANGE;

  /* hh <= 23 and mm <= 59, so the total is at most 1439 and fits in uint16_t. */
  uint32_t total = hh * 60u + mm;

  /* A null out-pointer is a caller error; the parse still validates and writes nothing. */
  if (minutes != nullptr) *minutes = (uint16_t)(total & 0xFFFFu);
  return HHMM_OK;
}
```
