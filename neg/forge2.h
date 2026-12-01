/* forge2.h: round 2, written after the round-1 rules existed. */
#ifndef FORGE2_H
#define FORGE2_H
#include "carat.h"
#include "carat_cap.h"
void forge2_void_detour(void *p); /* F7: void* -> carat_cap_out* is implicit in C */
void forge2_fnptr(void);          /* F8: call a capability through a re-typed function pointer */
void forge2_redeclare(void);      /* F9: a second, different prototype of a capability */
#endif
