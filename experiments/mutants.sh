#!/usr/bin/env bash
# E2b: do the proofs have teeth? Plant one bug at a time in a habit, re-prove,
# and list which claims the prover refutes. Restores every file it touches.
set -u
cd "$(dirname "$0")/.."
cp evidence/ledger.json /tmp/carat_ledger.bak
killed=0; total=0
mutate() { # file perl-expr label
  cp "$1" /tmp/carat_mut.bak
  perl -0pi -e "$2" "$1"
  if cmp -s "$1" /tmp/carat_mut.bak; then echo "!! mutant '$3' did not apply"; return; fi
  echo "== $3"
  out=$(bun tools/carat.ts prove "$(basename "$1" .c)" 2>&1 | grep -E '^(refuted|assumed)' | cut -c1-200)
  if [ -n "$out" ]; then echo "$out" | sed 's/^/   /'; killed=$((killed+1)); else echo "   SURVIVED: no claim refuted"; fi
  total=$((total+1))
  cp /tmp/carat_mut.bak "$1"
}
mutate examples/ratelimit.c 's/  if \(b->_tokens == 0\) return false;\n//' "take: drop the empty check"
mutate examples/ratelimit.c 's/carat_min_u32\(b->_capacity,/carat_min_u32(UINT32_MAX,/' "take: refill past capacity"
mutate examples/ratelimit.c 's/b->_last = carat_add_secs\(b->_last, secs\);/b->_last = carat_add_secs(b->_last, secs + 1);/' "take: advance last past now"
mutate examples/ratelimit.c 's/if \(refill_per_s == 0\) return RATELIMIT_ZERO_REFILL;//' "new: accept zero refill"
mutate examples/ratelimit.c 's/\._tokens = capacity,/._tokens = capacity - 1,/' "new: start one short"
mutate examples/ratelimit.c 's/b->_refill_per_s\)\)\);/b->_refill_per_s)));\n    b->_refill_per_s = 1;/' "take: frame violation (writes refill)"
mutate examples/port.c 's/i < raw\._len/i <= raw._len/' "port: read one past the end"
mutate examples/port.c 's/if \(raw\._len > 5\) return PORT_TOO_LONG;/if (raw._len > 9) return PORT_TOO_LONG;/' "port: allow 9 digits (equivalent: no law fixes the error code)"
mutate examples/port.c 's/if \(raw\._len > 5\) return PORT_TOO_LONG;/if (raw._len > 10) return PORT_TOO_LONG;/' "port: allow 10 digits (u32 overflow)"
mutate examples/port.c 's/if \(v > 65535\) return PORT_OUT_OF_RANGE;//' "port: drop the range check"
cp /tmp/carat_ledger.bak evidence/ledger.json
echo; echo "killed $killed of $total mutants"
