#include "atomic.h"
#include "atomic_peer.h"

uint32_t atomic_load(const atomic_ctr *c) {
  return __atomic_load_n(&((atomic_ctr *)c)->_v, __ATOMIC_ACQUIRE);
}

void atomic_one(atomic_ctr *c, uint32_t v) { __atomic_store_n(&c->_v, v, __ATOMIC_RELEASE); }

void atomic_over(atomic_ctr *c, uint32_t v) {
  __atomic_store_n(&c->_v, v, __ATOMIC_RELEASE);
  (void)__atomic_fetch_add(&c->_v, 1u, __ATOMIC_RELAXED);
}

void atomic_slack(atomic_ctr *c, uint32_t v) { __atomic_store_n(&c->_v, v, __ATOMIC_SEQ_CST); }

bool atomic_cas(atomic_ctr *c, uint32_t want, uint32_t next) {
  return __atomic_compare_exchange_n(&c->_v, &want, next, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE);
}

void atomic_seq_callee(atomic_ctr *c, uint32_t v) { c->_v = v; }

void atomic_hot_callee(atomic_ctr *c, uint32_t v) {
  (void)__atomic_fetch_add(&c->_v, v, __ATOMIC_ACQ_REL);
  __atomic_thread_fence(__ATOMIC_SEQ_CST);
}

void atomic_calls_seq(atomic_ctr *c, uint32_t v) { atomic_peer_seq(c, v); }

void atomic_calls_hot(atomic_ctr *c, uint32_t v) { atomic_peer_hot(c, v); }

void atomic_mutex_take(pthread_mutex_t *mu) { pthread_mutex_lock(mu); }
