/* cost.h: cost-model attacks (Neon review, 2026-12-01). */
#ifndef COST_H
#define COST_H

#include "carat.h"
#include "carat_cap.h"

void cost_var_memcpy(uint8_t *dst, const uint8_t *src, size_t n)
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
void cost_const_memcpy_ok(uint8_t *dst, const uint8_t *src)
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
void cost_hidden_table(carat_cap_out out) CARAT_USES("")
    CARAT_COST("alloc=0,copy=0,sync=0") CARAT_CONCURRENCY("sequential");
void cost_qsort_dispatch(uint32_t *a, size_t n)
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

#endif
