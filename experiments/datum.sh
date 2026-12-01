#!/usr/bin/env bash
# E3: the Datum Rule on plain C. What changes a datum, what needs a signature,
# and what a change recompiles. Restores every file it touches.
set -u
cd "$(dirname "$0")/.."
H=examples/ratelimit.h; C=examples/ratelimit.c
cp $H /tmp/carat_h.bak; cp $C /tmp/carat_c.bak
restore() { cp /tmp/carat_h.bak $H; cp /tmp/carat_c.bak $C; }
# make compares whole seconds: date an edit 5 s ahead so make sees it.
bump() { touch -t "$(date -v+5S +%Y%m%d%H%M.%S)" "$1"; }
trap 'restore; make -s >/dev/null' EXIT
make -s >/dev/null
bun tools/carat.ts datum lock >/dev/null

echo "## 1. reformat the datum and add comments (no meaning change)"
perl -0pi -e 's/\n\n/\n\n\/\/ a reviewer comment\n/g; s/  /    /g' $H
bun tools/carat.ts datum diff; restore; make -s >/dev/null

echo; echo "## 2. change the habit only (a different but equivalent body)"
perl -0pi -e 's/if \(b->_tokens == 0\) return false;/if (!b->_tokens) return false; \/\/ same/' $C; bump $C
bun tools/carat.ts datum diff
echo "-- recompiled by make:"; make -n | grep -oE '(examples|src)/[a-z_]+\.c' | sort -u
restore; make -s >/dev/null

echo; echo "## 3. weaken a law in the datum (needs a signature)"
perl -0pi -e 's/ratelimit_tokens\(&b\) == ratelimit_tokens\(&old\) - 1;/ratelimit_tokens(\&b) <= ratelimit_tokens(\&old);/' $H; bump $H
bun tools/carat.ts datum diff
echo "-- recompiled by make:"; make -n | grep -oE '(examples|src)/[a-z_]+\.c' | sort -u
restore; make -s >/dev/null

echo; echo "## 4. raise a ceiling in the datum (a weakening)"
perl -0pi -e 's/CARAT_COST\("alloc=0,copy=0,dispatch=0,sync=0"\) CARAT_CONCURRENCY\("sequential"\)\n        CARAT_STACK_BOUNDED/CARAT_COST("alloc=1,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")\n        CARAT_STACK_BOUNDED/' $H
bun tools/carat.ts datum diff
