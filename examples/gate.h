/* gate.h: DATUM. A small service at the `tasks` tier: one rate limiter per
 * tenant, one task per tenant, at most `limit` tasks at once. */
#ifndef GATE_H
#define GATE_H

#include "carat.h"
#include "carat_cap.h"

enum { GATE_MAX_TENANTS = 64 };

typedef struct {
  uint64_t admitted;
  uint64_t refused;
} gate_tally;

/* Replays a synthetic request stream for each tenant (a request every
 * 100 ms of synthetic time, bursts of `burst`). Deterministic. */
gate_tally gate_replay(uint32_t tenants, uint32_t requests, uint32_t burst, unsigned limit)
    CARAT_CONCURRENCY("tasks") CARAT_USES("") CARAT_COST("copy=0,sync=0");

void gate_report(carat_cap_out out, gate_tally t) CARAT_USES("out") CARAT_CONCURRENCY("sequential");

#endif
