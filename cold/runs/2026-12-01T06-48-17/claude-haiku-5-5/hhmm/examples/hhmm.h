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
