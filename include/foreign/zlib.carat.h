/* foreign/zlib.carat.h: the foreign datum for zlib (Hedron §13.4).
 * Every foreign declaration is an assumption until a check raises it.
 *
 *   assume zlib_roundtrip:  uncompress(compress(x)) == x, for any x
 *   assume zlib_bound:      compressed size <= compressBound(len(x))
 *
 * Raised to `checked` by checks/zlib_check.c: seeded samples, shrinking on
 * failure, the run recorded in evidence/checks.json. */
#ifndef ZLIB_CARAT_H
#define ZLIB_CARAT_H
#include <zlib.h>
#endif
