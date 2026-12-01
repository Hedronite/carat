/* poire.h: one C-POIRE condition per function. Each must be caught. */
#ifndef POIRE_H
#define POIRE_H
#include "carat.h"
#ifdef POIRE_WIDE
typedef long poire_word;
#endif
#define POIRE_SCALE(x) x * 4
#define POIRE_LOG(n) poire_count += (n);
#define POIRE_MAX(a, b) ((a) > b ? (a) : (b))
size_t poire_strcpy(char *dst, const char *src); /* CC-09 */
bool poire_realloc(uint8_t **p, size_t n);       /* CC-05 */
void *poire_mul(size_t count);                   /* CC-08 */
uint32_t poire_pun(const uint8_t *buf);          /* CC-04 */
size_t poire_shlemiel(const char *s);            /* CC-30 */
long poire_lp64(long x);                         /* CC-24 */
size_t poire_stack(size_t n);                    /* CC-10 */
extern int poire_count;
#endif
