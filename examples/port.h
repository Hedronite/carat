/* port.h: DATUM. A parser fn: the one exit from the Untrusted label. */
#ifndef PORT_H
#define PORT_H

#include "carat.h"

CARAT_EVIDENCE_FLOOR("total=proven");

typedef enum {
  PORT_OK = 0,
  PORT_EMPTY,
  PORT_NOT_DIGIT,
  PORT_TOO_LONG,
  PORT_OUT_OF_RANGE,
} port_error;

/* "1".."65535", decimal, no sign, no leading zero, no whitespace. */
[[nodiscard]] port_error port_parse(carat_untrusted_bytes raw,
                                    uint16_t *out) CARAT_PARSER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

/* Law: whatever parses, prints back to the same bytes. */
static inline bool law_port_roundtrip(uint16_t p) CARAT_LAW("accepted") {
  uint8_t buf[5];
  size_t n = 0;
  uint16_t v = p;
  uint8_t rev[5];
  if (p == 0) return true;
  while (v > 0 && n < 5) {
    rev[n++] = (uint8_t)('0' + v % 10);
    v = (uint16_t)(v / 10);
  }
  for (size_t i = 0; i < n; i++) buf[i] = rev[n - 1 - i];
  uint16_t back = 0;
  return port_parse(carat_untrusted(buf, n), &back) == PORT_OK && back == p;
}

#endif
