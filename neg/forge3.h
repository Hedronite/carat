/* forge3.h: round 3 forgery attacks (Neon review, 2026-12-01).
 * Every function here attempts to forge a capability, launder Untrusted,
 * read a private field, or hide an unchecked boundary using only constructs
 * allowed by the Carat 0.0.1 subset. Every one must be refused. */
#ifndef FORGE3_H
#define FORGE3_H

#include "carat.h"
#include "carat_cap.h"
#include "ratelimit.h"

void forge3_typedef_cap(void) CARAT_USES("out");
size_t forge3_typedef_untrusted(carat_untrusted_bytes raw);
uint32_t forge3_typedef_priv(const ratelimit_bucket *b);
void forge3_wrap_memcpy(void) CARAT_USES("out");
size_t forge3_wrap_untrusted(carat_untrusted_bytes raw);
void forge3_wrap_union(void) CARAT_USES("out");
void forge3_wrap_zero_init(void) CARAT_USES("out");
void forge3_file_scope(void) CARAT_USES("out");
void forge3_local_static(void) CARAT_USES("out");
void forge3_static_lib(void) CARAT_USES("")
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
/* Control: wrapping a legitimately passed capability in a local struct without
 * forging, erasing to void*, or zero-initializing it is allowed. */
void forge3_wrap_ok(carat_cap_out out) CARAT_USES("out");

#endif
