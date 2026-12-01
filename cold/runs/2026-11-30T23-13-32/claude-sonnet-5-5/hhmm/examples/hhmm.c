#include "hhmm.h"

hhmm_error hhmm_parse(calx_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5u) return HHMM_BAD_LENGTH;

  const uint8_t h1 = raw._bytes[0];
  const uint8_t h0 = raw._bytes[1];
  const uint8_t sep = raw._bytes[2];
  const uint8_t m1 = raw._bytes[3];
  const uint8_t m0 = raw._bytes[4];

  if (h1 < '0' || h1 > '9') return HHMM_BAD_FORMAT;
  if (h0 < '0' || h0 > '9') return HHMM_BAD_FORMAT;
  if (sep != ':') return HHMM_BAD_FORMAT;
  if (m1 < '0' || m1 > '9') return HHMM_BAD_FORMAT;
  if (m0 < '0' || m0 > '9') return HHMM_BAD_FORMAT;

  /* Every byte is a digit here, so none of the arithmetic below can trap. */
  const uint32_t zero = (uint32_t)'0';
  const uint32_t hh = ((uint32_t)h1 - zero) * 10u + ((uint32_t)h0 - zero);
  const uint32_t mm = ((uint32_t)m1 - zero) * 10u + ((uint32_t)m0 - zero);

  if (hh > 23u || mm > 59u) return HHMM_OUT_OF_RANGE;

  *minutes = (uint16_t)(hh * 60u + mm);
  return HHMM_OK;
}
