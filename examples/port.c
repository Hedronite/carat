/* port.c: HABIT. */
#include "port.h"

port_error port_parse(carat_untrusted_bytes raw, uint16_t *out) {
  if (raw._len == 0) return PORT_EMPTY;
  if (raw._len > 5) return PORT_TOO_LONG;
  if (raw._bytes[0] == '0') return PORT_OUT_OF_RANGE;
  uint32_t v = 0;
  for (size_t i = 0; i < raw._len; i++) {
    uint8_t c = raw._bytes[i];
    if (c < '0' || c > '9') return PORT_NOT_DIGIT;
    v = v * 10 + (uint32_t)(c - '0'); /* at most 5 digits: < 100000, no overflow */
  }
  if (v > 65535) return PORT_OUT_OF_RANGE;
  *out = (uint16_t)v;
  return PORT_OK;
}
