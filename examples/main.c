/* main.c: the grant point. Only main may create capabilities. */
#include <string.h>

#include "carat_cap.h"
#include "gate.h"
#include "histo.h"

int main(void) {
  carat_cap_out out = carat_grant_out();
  carat_cap_clock clock = carat_grant_clock();

  carat_instant t0 = carat_clock_now(clock);
  gate_tally t = gate_replay(48, 20000, 7, 4);
  carat_instant t1 = carat_clock_now(clock);
  gate_report(out, t);
  carat_duration el = carat_since(t1, t0);
  carat_out_u64(out, "elapsed_us ", el.sec * 1000000 + el.nsec / 1000);

  static uint8_t data[1 << 20];
  uint64_t x = 0x9E3779B97F4A7C15u;
  for (size_t i = 0; i < sizeof data; i++) {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    data[i] = (uint8_t)x;
  }
  uint64_t h[256];
  histo_bytes(data, sizeof data, h);
  carat_out_u64(out, "histo_digest ", histo_digest(h));
  return 0;
}
