#include "check.h"
#include "ratelimit.h"
static carat_instant at(uint64_t s, uint32_t ns) { return (carat_instant){s, ns}; }
int main(void) {
  ratelimit_bucket b;
  CHECK(ratelimit_new(&b, 0, 1, at(0, 0)) == RATELIMIT_ZERO_CAPACITY);
  CHECK(ratelimit_new(&b, 1, 0, at(0, 0)) == RATELIMIT_ZERO_REFILL);
  CHECK(ratelimit_new(&b, 3, 2, at(10, 0)) == RATELIMIT_OK);
  CHECK(ratelimit_tokens(&b) == 3 && ratelimit_capacity(&b) == 3 &&
        ratelimit_refill_per_s(&b) == 2);
  for (int i = 0; i < 3; i++) CHECK(ratelimit_take(&b, at(10, 5)));
  CHECK(!ratelimit_take(&b, at(10, 999999999))); /* empty within the second */
  CHECK(ratelimit_take(&b, at(11, 1)));          /* +2 after one second */
  CHECK(ratelimit_tokens(&b) == 1);
  CHECK(ratelimit_last(&b).sec == 11 && ratelimit_last(&b).nsec == 0);
  CHECK(ratelimit_take(&b, at(500, 0)) && ratelimit_tokens(&b) == 2); /* refills cap at capacity */
  CHECK(!ratelimit_take(&b, at(3, 0)) || ratelimit_tokens(&b) < 2); /* time going back: no refill */
  return CHECK_DONE();
}
