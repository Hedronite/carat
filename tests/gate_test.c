#include "check.h"
#include "gate.h"
int main(void) {
  gate_tally a = gate_replay(8, 1000, 7, 2);
  gate_tally b = gate_replay(8, 1000, 7, 8);
  CHECK(a.admitted + a.refused == 8000);
  /* Demand (7 per 100 ms) far exceeds supply (5 per s), so each tenant gets its
   * 10 initial tokens plus 5 per whole second: 1000 requests in bursts of 7 are
   * 143 bursts, 14.3 s, 14 whole seconds -> 10 + 5 * 14 = 80 per tenant. */
  CHECK(a.admitted == 8u * 80u);
  CHECK(a.admitted == b.admitted &&
        a.refused == b.refused); /* the limit changes nothing but speed */
  gate_tally z = gate_replay(0, 1000, 7, 2);
  CHECK(z.admitted == 0 && z.refused == 0);
  gate_tally m = gate_replay(100, 10, 1, 4); /* clamped to GATE_MAX_TENANTS */
  CHECK(m.admitted + m.refused == (uint64_t)GATE_MAX_TENANTS * 10);
  printf("admitted %llu\n", (unsigned long long)a.admitted);
  return CHECK_DONE();
}
