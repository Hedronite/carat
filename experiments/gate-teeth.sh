#!/usr/bin/env bash
# Does the C-TOPS gate fail for the right reason? Plant one violation at a
# time, run the gate, print the failing layers and laws. Restores every file.
set -u
cd "$(dirname "$0")/.."
plant() { # file perl-expr label
  cp "$1" /tmp/carat_teeth.bak
  perl -0pi -e "$2" "$1"
  echo "== $3"
  bun tools/ctops.ts gate --json 2>/dev/null | bun -e '
    const r = JSON.parse(await Bun.stdin.text());
    const bad = r.layers.filter((l) => l.outcome === "fail").map((l) => l.id);
    const laws = r.laws.filter((l) => l.verdict === "refuse").map((l) => `${l.id} (${l.title})`);
    console.log(`   verdict ${r.verdict}; failing layers: ${bad.join(", ") || "none"}; refused laws: ${laws.join("; ") || "none"}`);'
  cp /tmp/carat_teeth.bak "$1"
}
plant examples/bytebuf.c 's/  bytebuf_free\(&scratch\);\n  return e;/  return e;/' "a leak: drop the cleanup free in bytebuf_join"
plant examples/str8.c 's/#include <string.h>\n/#include <string.h>\nstatic char g_[8];\nstatic void legacy_(const char *s) { strcpy(g_, s); }\n/; s/(bool str8_eq\(str8 a, str8 b\) \{)/$1\n  legacy_("x");/' "a banned function: strcpy in str8"
plant examples/arena.c 's/  a->_offset = aligned \+ size;/  a->_offset = aligned + size;\n  if (size == 3) a->_offset = 0;/' "a logic bug the tests miss: arena forgets size-3 blocks"
plant examples/port.c 's/if \(v > 65535\) return PORT_OUT_OF_RANGE;/if (v > 65536) return PORT_OUT_OF_RANGE;/' "an off-by-one in the parser"
