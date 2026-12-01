/* ratelimit.c: HABIT. Grown from ratelimit.h; free to change. */
#include "ratelimit.h"

uint32_t ratelimit_tokens(const ratelimit_bucket *b) { return b->_tokens; }
uint32_t ratelimit_capacity(const ratelimit_bucket *b) { return b->_capacity; }
uint32_t ratelimit_refill_per_s(const ratelimit_bucket *b) { return b->_refill_per_s; }
carat_instant ratelimit_last(const ratelimit_bucket *b) { return b->_last; }

ratelimit_error ratelimit_new(ratelimit_bucket *out, uint32_t capacity, uint32_t refill_per_s,
                              carat_instant now) {
  if (capacity == 0) return RATELIMIT_ZERO_CAPACITY;
  if (refill_per_s == 0) return RATELIMIT_ZERO_REFILL;
  *out = (ratelimit_bucket){
      ._capacity = capacity, ._tokens = capacity, ._refill_per_s = refill_per_s, ._last = now};
  return RATELIMIT_OK;
}

bool ratelimit_take(ratelimit_bucket *b, carat_instant now) {
  uint64_t secs = carat_since(now, b->_last).sec;
  if (secs > 0) {
    uint32_t s32 = secs > UINT32_MAX ? UINT32_MAX : (uint32_t)secs;
    b->_tokens = carat_min_u32(
        b->_capacity, carat_sat_add_u32(b->_tokens, carat_sat_mul_u32(s32, b->_refill_per_s)));
    b->_last = carat_add_secs(b->_last, secs); /* never passes now: guard unreachable */
  }
  if (b->_tokens == 0) return false;
  b->_tokens -= 1; /* tokens > 0 here: guard unreachable */
  return true;
}
