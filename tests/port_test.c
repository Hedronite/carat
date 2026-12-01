#include <string.h>
#include "check.h"
#include "port.h"
static port_error p(const char *s, uint16_t *out) {
  return port_parse(carat_untrusted((const uint8_t *)s, strlen(s)), out);
}
int main(void) {
  uint16_t v = 0;
  CHECK(p("1", &v) == PORT_OK && v == 1);
  CHECK(p("8080", &v) == PORT_OK && v == 8080);
  CHECK(p("65535", &v) == PORT_OK && v == 65535);
  CHECK(p("", &v) == PORT_EMPTY);
  CHECK(p("0", &v) == PORT_OUT_OF_RANGE);
  CHECK(p("080", &v) == PORT_OUT_OF_RANGE);
  CHECK(p("65536", &v) == PORT_OUT_OF_RANGE);
  CHECK(p("123456", &v) == PORT_TOO_LONG);
  CHECK(p("80a", &v) == PORT_NOT_DIGIT);
  CHECK(p("8 0", &v) == PORT_NOT_DIGIT);
  for (uint32_t i = 1; i <= 65535; i += 97) CHECK(law_port_roundtrip((uint16_t)i));
  return CHECK_DONE();
}
