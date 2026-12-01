/* carat_cap.h: capabilities. No ambient authority (Hedron §9.4).
 *
 * A capability is a value passed by parameter. The functions in this header
 * are the only code allowed to touch the OS; the checker treats them as
 * trusted boundaries and never traverses them. Grants are made only by main.
 */
#ifndef CARAT_CAP_H
#define CARAT_CAP_H

#include "carat.h"

typedef struct {
  int _granted;
} carat_cap_clock;
typedef struct {
  int _fd;
} carat_cap_out;

/* Grants: callable only from main (rule CARAT-AUTH-003). */
carat_cap_clock carat_grant_clock(void) CARAT_CAPABILITY("grant");
carat_cap_out carat_grant_out(void) CARAT_CAPABILITY("grant");

carat_instant carat_clock_now(carat_cap_clock c) CARAT_CAPABILITY("clock");
void carat_out_write(carat_cap_out o, const char *s, size_t n) CARAT_CAPABILITY("out");
void carat_out_u64(carat_cap_out o, const char *label, uint64_t v) CARAT_CAPABILITY("out");

#endif
