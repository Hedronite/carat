/* web/handler.c: the web modus entry. A handler that receives a request
 * body as Untrusted bytes and leaves the label only through port_parse. */
#include "port.h"

static uint8_t body_[256];

uint8_t *handler_buffer(void);
int32_t handle_set_port(uint32_t len);

uint8_t *handler_buffer(void) { return body_; }

/* Returns the port, or -(error code). */
int32_t handle_set_port(uint32_t len) {
  carat_untrusted_bytes raw = carat_untrusted(body_, len <= sizeof body_ ? len : sizeof body_);
  uint16_t port = 0;
  port_error e = port_parse(raw, &port);
  if (e != PORT_OK) return -(int32_t)e;
  return (int32_t)port;
}
