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
