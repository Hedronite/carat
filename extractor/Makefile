LLVM_CONFIG ?= /opt/homebrew/opt/llvm@23/bin/llvm-config
CXX         ?= /opt/homebrew/opt/llvm@23/bin/clang++
EXTRA_CXXFLAGS ?=
UNAME_S     := $(shell uname -s)
ifeq ($(UNAME_S),Darwin)
  OUT       := carat_extract.dylib
  SHLIB_LDFLAGS := -shared -undefined dynamic_lookup
else
  OUT       := carat_extract.so
  SHLIB_LDFLAGS := -shared
endif
CXXFLAGS    := $(shell $(LLVM_CONFIG) --cxxflags) $(EXTRA_CXXFLAGS) -std=c++17 -fPIC -Wall -Wextra -Wno-unused-parameter -O2
EXTRA_LDFLAGS ?=
LDFLAGS     := $(SHLIB_LDFLAGS) $(EXTRA_LDFLAGS) $(shell $(LLVM_CONFIG) --ldflags) -lclang-cpp -lLLVM-23

all: $(OUT)

$(OUT): carat_extract.cpp
	$(CXX) $(CXXFLAGS) $< $(LDFLAGS) -o $@

clean:
	rm -f carat_extract.dylib carat_extract.so

.PHONY: all clean
