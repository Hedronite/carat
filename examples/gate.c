/* gate.c: HABIT. */
#include "gate.h"

#include "carat_task.h"
#include "ratelimit.h"

typedef struct {
  uint32_t tenant;
  uint32_t requests;
  uint32_t burst;
  gate_tally tally;
} tenant_job;

static void run_tenant(void *arg) {
  tenant_job *j = arg;
  ratelimit_bucket b;
  if (ratelimit_new(&b, 10, 5, (carat_instant){0}) != RATELIMIT_OK) return;
  carat_instant now = {0};
  for (uint32_t r = 0; r < j->requests; r++) {
    /* bursts of `burst` requests at one instant, then 100 ms (+ tenant skew) */
    if (j->burst != 0 && r % j->burst == 0)
      now = carat_add_ns(now, UINT32_C(100000000) + j->tenant);
    if (ratelimit_take(&b, now))
      j->tally.admitted += 1;
    else
      j->tally.refused += 1;
  }
}

gate_tally gate_replay(uint32_t tenants, uint32_t requests, uint32_t burst, unsigned limit) {
  tenant_job jobs[GATE_MAX_TENANTS];
  uint32_t n = tenants < GATE_MAX_TENANTS ? tenants : GATE_MAX_TENANTS;
  carat_scope s;
  carat_scope_open(&s, limit);
  for (uint32_t t = 0; t < n; t++) {
    jobs[t] = (tenant_job){.tenant = t, .requests = requests, .burst = burst};
    if (!carat_scope_spawn(&s, run_tenant, &jobs[t])) run_tenant(&jobs[t]);
  }
  carat_scope_close(&s); /* every child has finished; jobs are ours again */
  gate_tally total = {0};
  for (uint32_t t = 0; t < n; t++) {
    total.admitted += jobs[t].tally.admitted;
    total.refused += jobs[t].tally.refused;
  }
  return total;
}

void gate_report(carat_cap_out out, gate_tally t) {
  carat_out_u64(out, "admitted ", t.admitted);
  carat_out_u64(out, "refused  ", t.refused);
}
