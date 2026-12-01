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
