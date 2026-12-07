/* tests/spsc_ring_test.c: unit tests, a wrap-around run, and a real
 * producer/consumer pair. The threaded leg needs pthreads, which wasi lacks,
 * so it sits behind __wasi__ and the parity leg runs the rest unchanged. */
#include "check.h"

#include <string.h>

#include "spsc_ring.h"

#if !defined(__wasi__)
#include <pthread.h>
#endif

static void test_empty(void) {
  spsc_ring_t r;
  spsc_ring_init(&r);
  CHECK(spsc_ring_len(&r) == 0);
  uint32_t out = 123u;
  CHECK(!spsc_ring_pop(&r, &out));
  CHECK(out == 123u); /* a refused pop writes nothing */
}

static void test_fill_and_refuse(void) {
  spsc_ring_t r;
  spsc_ring_init(&r);
  for (uint32_t i = 0; i < SPSC_RING_CAP; i++) CHECK(spsc_ring_push(&r, i));
  CHECK(spsc_ring_len(&r) == SPSC_RING_CAP);
  CHECK(!spsc_ring_push(&r, 99u));
  CHECK(spsc_ring_len(&r) == SPSC_RING_CAP);
  for (uint32_t i = 0; i < SPSC_RING_CAP; i++) {
    uint32_t out = 0;
    CHECK(spsc_ring_pop(&r, &out));
    CHECK(out == i);
  }
  CHECK(spsc_ring_len(&r) == 0);
  uint32_t out = 0;
  CHECK(!spsc_ring_pop(&r, &out));
}

static void test_fifo_across_wrap(void) {
  spsc_ring_t r;
  spsc_ring_init(&r);
  /* Many more items than slots: the cursors wrap the mask hundreds of times. */
  const uint32_t rounds = 1000u;
  uint32_t next = 0;
  uint32_t expect = 0;
  for (uint32_t round = 0; round < rounds; round++) {
    for (uint32_t i = 0; i < SPSC_RING_CAP / 2u; i++) {
      CHECK(spsc_ring_push(&r, next));
      next += 1u;
    }
    for (uint32_t i = 0; i < SPSC_RING_CAP / 2u; i++) {
      uint32_t out = 0;
      CHECK(spsc_ring_pop(&r, &out));
      CHECK(out == expect);
      expect += 1u;
    }
    CHECK(spsc_ring_len(&r) == 0);
  }
  CHECK(next == expect);
}

static void test_interleaved_order(void) {
  spsc_ring_t r;
  spsc_ring_init(&r);
  /* A partially full ring must still hand back in push order. */
  for (uint32_t i = 0; i < 5u; i++) CHECK(spsc_ring_push(&r, 100u + i));
  CHECK(spsc_ring_len(&r) == 5u);
  for (uint32_t i = 0; i < 3u; i++) {
    uint32_t out = 0;
    CHECK(spsc_ring_pop(&r, &out));
    CHECK(out == 100u + i);
  }
  for (uint32_t i = 0; i < 4u; i++) CHECK(spsc_ring_push(&r, 200u + i));
  CHECK(spsc_ring_len(&r) == 6u);
  for (uint32_t i = 0; i < 6u; i++) {
    uint32_t out = 0;
    CHECK(spsc_ring_pop(&r, &out));
    CHECK(out == (i < 2u ? 103u + i : 198u + i));
  }
  CHECK(spsc_ring_len(&r) == 0);
}

#if !defined(__wasi__)
/* One producer, one consumer, no lock: every value that is sent arrives once,
 * in order, and the ring never loses or duplicates one. */
#define STRESS_ITEMS 20000u

typedef struct {
  spsc_ring_t ring;
  uint32_t produced;
  uint32_t consumed;
  uint32_t broken; /* set when the consumer sees a value out of turn */
} stress_ctx;

static stress_ctx g_stress;

static void *stress_producer(void *arg) {
  (void)arg;
  for (uint32_t i = 0; i < STRESS_ITEMS; i++) {
    /* Full: the consumer has to drain before this can advance. */
    while (!spsc_ring_push(&g_stress.ring, i)) {
    }
  }
  __atomic_store_n(&g_stress.produced, STRESS_ITEMS, __ATOMIC_RELEASE);
  return NULL;
}

static void *stress_consumer(void *arg) {
  (void)arg;
  uint32_t expect = 0;
  for (;;) {
    uint32_t out = 0;
    if (spsc_ring_pop(&g_stress.ring, &out)) {
      if (out != expect) g_stress.broken = 1u;
      expect += 1u;
      continue;
    }
    if (__atomic_load_n(&g_stress.produced, __ATOMIC_ACQUIRE) == STRESS_ITEMS) {
      /* The producer is done; drain what is still in flight, then stop. */
      while (spsc_ring_pop(&g_stress.ring, &out)) {
        if (out != expect) g_stress.broken = 1u;
        expect += 1u;
      }
      break;
    }
  }
  g_stress.consumed = expect;
  return NULL;
}

static void test_threaded_spsc(void) {
  memset(&g_stress, 0, sizeof g_stress);
  spsc_ring_init(&g_stress.ring);
  pthread_t producer_thread;
  pthread_t consumer_thread;
  CHECK(pthread_create(&producer_thread, NULL, stress_producer, NULL) == 0);
  CHECK(pthread_create(&consumer_thread, NULL, stress_consumer, NULL) == 0);
  CHECK(pthread_join(producer_thread, NULL) == 0);
  CHECK(pthread_join(consumer_thread, NULL) == 0);
  CHECK(g_stress.broken == 0u);
  CHECK(g_stress.consumed == STRESS_ITEMS);
}
#endif

int main(void) {
  test_empty();
  test_fill_and_refuse();
  test_fifo_across_wrap();
  test_interleaved_order();
#if !defined(__wasi__)
  test_threaded_spsc();
#endif
  return CHECK_DONE();
}
