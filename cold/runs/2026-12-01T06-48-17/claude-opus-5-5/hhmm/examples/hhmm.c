/* hhmm.c: habit for hhmm.h. */
#include "hhmm.h"

static bool hhmm_is_digit(uint8_t c) { return c >= (uint8_t)'0' && c <= (uint8_t)'9'; }

/* Caller has checked hhmm_is_digit(c), so the subtraction cannot underflow. */
static uint32_t hhmm_digit_value(uint8_t c) { return (uint32_t)(c - (uint8_t)'0'); }

hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes) {
  if (raw._len != 5u || !raw._bytes) return HHMM_BAD_LENGTH;

  const uint8_t *b = raw._bytes;
  if (!hhmm_is_digit(b[0]) || !hhmm_is_digit(b[1]) || b[2] != (uint8_t)':' ||
      !hhmm_is_digit(b[3]) || !hhmm_is_digit(b[4]))
    return HHMM_BAD_FORMAT;

  uint32_t h = hhmm_digit_value(b[0]) * 10u + hhmm_digit_value(b[1]); /* <= 99 */
  uint32_t m = hhmm_digit_value(b[3]) * 10u + hhmm_digit_value(b[4]); /* <= 99 */
  if (h > 23u || m > 59u) return HHMM_OUT_OF_RANGE;

  if (!minutes) return HHMM_BAD_FORMAT;

  uint32_t total = h * 60u + m; /* <= 23*60+59 = 1439 */
  *minutes = (uint16_t)(total & 0xFFFFu);
  return HHMM_OK;
}
