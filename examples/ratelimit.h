/* ratelimit.h: DATUM. A port of Hedron sketch v0.0.8 §17.1 to Carat.
 *
 * Every line of this file is the signed surface. The checker hashes its
 * canonical AST (comments and layout excluded) for acceptance.
 */
#ifndef RATELIMIT_H
#define RATELIMIT_H

#include "carat.h"

CARAT_EVIDENCE_FLOOR("law=proven,invariant=proven,total=proven");

/* Opaque by convention: fields beginning with '_' are readable only in
 * ratelimit.c (rule CARAT-PRIV-001). The layout is in the datum so a Bucket
 * can live on the stack with no allocation, which Hedron's `unique Bucket`
 * value also promises. */
typedef struct {
  uint32_t _capacity;
  uint32_t _tokens;
  uint32_t _refill_per_s;
  carat_instant _last;
} ratelimit_bucket;

uint32_t ratelimit_tokens(const ratelimit_bucket *b) CARAT_OBSERVER CARAT_TOTAL;
uint32_t ratelimit_capacity(const ratelimit_bucket *b) CARAT_OBSERVER CARAT_TOTAL;
uint32_t ratelimit_refill_per_s(const ratelimit_bucket *b) CARAT_OBSERVER CARAT_TOTAL;
carat_instant ratelimit_last(const ratelimit_bucket *b) CARAT_OBSERVER CARAT_TOTAL;

typedef enum {
  RATELIMIT_OK = 0,
  RATELIMIT_ZERO_CAPACITY,
  RATELIMIT_ZERO_REFILL,
} ratelimit_error;

/* Hedron refines the parameters (capacity >= 1); C has no refinement types,
 * so the refinement becomes a closed error set at the one entry point. */
[[nodiscard]] ratelimit_error ratelimit_new(ratelimit_bucket *out, uint32_t capacity,
                                            uint32_t refill_per_s, carat_instant now) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

/* modifies { tokens, last } */
bool ratelimit_take(ratelimit_bucket *b, carat_instant now) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

/* ---- Invariant and laws: pure predicates over observers. ---- */

static inline bool ratelimit_invariant(const ratelimit_bucket *b) CARAT_INVARIANT {
  return ratelimit_tokens(b) <= ratelimit_capacity(b) && ratelimit_capacity(b) >= 1 &&
         ratelimit_refill_per_s(b) >= 1 && carat_instant_valid(ratelimit_last(b));
}

static inline bool law_new_is_full(uint32_t capacity, uint32_t refill_per_s, carat_instant now)
    CARAT_LAW("accepted") {
  ratelimit_bucket b;
  if (capacity < 1 || refill_per_s < 1) return true;
  return ratelimit_new(&b, capacity, refill_per_s, now) == RATELIMIT_OK &&
         ratelimit_tokens(&b) == capacity;
}

static inline bool law_take_spends_one(ratelimit_bucket b, carat_instant now)
    CARAT_LAW("proposed") {
  const ratelimit_bucket old = b;
  bool took = ratelimit_take(&b, now);
  return !(carat_since(now, ratelimit_last(&old)).sec < 1 && took) ||
         ratelimit_tokens(&b) == ratelimit_tokens(&old) - 1;
}

static inline bool law_refusal_means_empty(ratelimit_bucket b, carat_instant now)
    CARAT_LAW("proposed") {
  return ratelimit_take(&b, now) || ratelimit_tokens(&b) == 0;
}

static inline bool law_refills_after_idle(ratelimit_bucket b, carat_instant now)
    CARAT_LAW("proposed") {
  return !(carat_since(now, ratelimit_last(&b)).sec >= 1) || ratelimit_take(&b, now);
}

/* Frame: take changes only tokens and last. */
static inline bool law_take_frame(ratelimit_bucket b, carat_instant now) CARAT_LAW("proposed") {
  const ratelimit_bucket old = b;
  (void)ratelimit_take(&b, now);
  return ratelimit_capacity(&b) == ratelimit_capacity(&old) &&
         ratelimit_refill_per_s(&b) == ratelimit_refill_per_s(&old);
}

#endif
