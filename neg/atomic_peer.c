#include "atomic_peer.h"

void atomic_peer_hot(atomic_ctr *c, uint32_t v) {
  (void)__atomic_fetch_add(&c->_v, v, __ATOMIC_ACQ_REL);
}

void atomic_peer_seq(atomic_ctr *c, uint32_t v) { c->_v = v; }
