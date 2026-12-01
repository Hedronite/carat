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
