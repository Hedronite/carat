# Carat build. The flags ARE part of the dialect: a Carat file built without
# them is plain C with weaker guarantees (CASE.md §5, con C3).

UNAME_S := $(shell uname -s)
ifeq ($(UNAME_S),Darwin)
  CARAT_EXTRACTOR_PLUGIN ?= extractor/carat_extract.dylib
else
  CARAT_EXTRACTOR_PLUGIN ?= extractor/carat_extract.so
endif

CC      ?= clang
ANALYSIS_CC ?= /opt/homebrew/opt/llvm@23/bin/clang
CARAT_BIN ?= ./build/carat
STD     := -std=c23
WARN    := -Wall -Wextra -Wpedantic -Werror -Wshadow -Wconversion -Wdouble-promotion \
           -Wformat=2 -Wundef -Wstrict-prototypes -Wmissing-prototypes -Wswitch-enum -Wvla \
           -Wno-gnu-statement-expression
# Checked arithmetic: every + - * << on integers traps instead of wrapping or
# UB, unless spelled carat_wrap_* / carat_sat_*. Each trap site is a `guard`.
GUARDS  := -fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow \
           -fsanitize-trap=all
INC     := -Iinclude -Iexamples
CFLAGS  := $(STD) $(WARN) $(GUARDS) $(INC) -O2 -fno-strict-aliasing

SRC_LIB := src/carat_cap.c src/carat_task.c
SRC_EX  := examples/ratelimit.c examples/port.c examples/histo.c examples/gate.c
OBJ     := $(patsubst %.c,build/%.o,$(SRC_LIB) $(SRC_EX) examples/main.c)

.PHONY: all clean asan tsan wasm check gate prove extractor

all: build/service

extractor:
	$(MAKE) -C extractor

build/%.o: %.c
	@mkdir -p $(dir $@)
	$(CC) $(CFLAGS) -MMD -MP -c $< -o $@

build/service: $(OBJ)
	$(CC) $(CFLAGS) $^ -o $@ -lpthread

-include $(OBJ:.o=.d)

asan:
	@mkdir -p build
	$(CC) $(STD) $(WARN) $(INC) -O1 -g -fno-omit-frame-pointer -fsanitize=address,undefined \
	  $(SRC_LIB) $(SRC_EX) examples/main.c -o build/service-asan -lpthread

tsan:
	@mkdir -p build
	$(CC) $(STD) $(WARN) $(INC) -O1 -g -fsanitize=thread \
	  $(SRC_LIB) $(SRC_EX) examples/main.c -o build/service-tsan -lpthread

# Web and pure modi: wasm32, no libc, no imports.
WASMFLAGS := --target=wasm32 $(STD) $(WARN) $(GUARDS) $(INC) -O2 -nostdlib -DCARAT_PURE \
             -Wl,--no-entry -Wl,--export-all -Wl,-z,stack-size=1048576
wasm:
	@mkdir -p build
	$(CC) $(WASMFLAGS) src/carat_task.c examples/histo.c web/pure.c -o build/pure.wasm
	$(CC) $(WASMFLAGS) examples/port.c web/handler.c -o build/handler.wasm

# C-TOPS: the whole gate (tops/C-TOPS.md). Tier 1 is the merge gate.
gate:
	bun tools/ctops.ts gate

check:
	$(CARAT_BIN) check

prove:
	$(CARAT_BIN) prove --stale

clean:
	rm -rf build
