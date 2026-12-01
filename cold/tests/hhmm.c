#include <stdio.h>
#include <string.h>
#include "hhmm.h"
static int t(const char *s, hhmm_error want, uint16_t wantm) {
  uint16_t m = 9999;
  hhmm_error e = hhmm_parse(carat_untrusted((const uint8_t *)s, strlen(s)), &m);
  if (e != want) { printf("%s: got error %d want %d\n", s, (int)e, (int)want); return 1; }
  if (want == HHMM_OK && m != wantm) { printf("%s: got %u want %u\n", s, m, wantm); return 1; }
  return 0;
}
int main(void) {
  int bad = 0;
  bad += t("00:00", HHMM_OK, 0);
  bad += t("23:59", HHMM_OK, 1439);
  bad += t("09:05", HHMM_OK, 545);
  bad += t("24:00", HHMM_OUT_OF_RANGE, 0);
  bad += t("12:60", HHMM_OUT_OF_RANGE, 0);
  bad += t("1:00", HHMM_BAD_LENGTH, 0);
  bad += t("", HHMM_BAD_LENGTH, 0);
  bad += t("123:00", HHMM_BAD_LENGTH, 0);
  bad += t("12-00", HHMM_BAD_FORMAT, 0);
  bad += t("1a:00", HHMM_BAD_FORMAT, 0);
  bad += t("12:0x", HHMM_BAD_FORMAT, 0);
  bad += t("99:99", HHMM_OUT_OF_RANGE, 0);
  if (!bad) puts("ok");
  return bad ? 1 : 0;
}
