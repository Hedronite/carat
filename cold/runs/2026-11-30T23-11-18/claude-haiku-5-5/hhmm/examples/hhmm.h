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
