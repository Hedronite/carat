/* neg.h: every function here makes one false promise. Each must be caught. */
#ifndef NEG_H
#define NEG_H
#include "carat.h"
#include "carat_cap.h"
#include "ratelimit.h"
#include "carat_task.h"

/* 1 */ size_t neg_alloc(size_t n) CARAT_COST("alloc=0");
/* 2 */ void neg_ambient(const char *msg) CARAT_USES("");
/* 3 */ carat_instant neg_uses(carat_cap_clock c);
/* 4 */ size_t neg_label(carat_untrusted_bytes raw);
/* 5 */ void neg_tier(void) CARAT_CONCURRENCY("sequential");
/* 6 */ uint32_t neg_private(const ratelimit_bucket *b);
/* 7 */ uint64_t neg_recurse(uint64_t n) CARAT_STACK_BOUNDED;
/* 8 */ int neg_dispatch(int (*f)(int), int x) CARAT_COST("dispatch=0");
/* 9 */ void neg_raw_thread(void);
/* 10 */ carat_cap_clock neg_grant(void);
/* 11 */ bool neg_parser(carat_untrusted_bytes raw) CARAT_PARSER;
/* 12 */ size_t neg_foreign(const char *s) CARAT_COST("alloc=0");
/* 13 */ bool neg_take_twice(ratelimit_bucket *b, carat_instant now) CARAT_COST("alloc=0")
    CARAT_CONCURRENCY("sequential");
#endif
