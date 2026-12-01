LLVM_CONFIG := /opt/homebrew/opt/llvm@23/bin/llvm-config
CXX         := /opt/homebrew/opt/llvm@23/bin/clang++
CXXFLAGS    := $(shell $(LLVM_CONFIG) --cxxflags) -std=c++17 -fPIC -Wall -Wextra -Wno-unused-parameter -O2
LDFLAGS     := -shared -undefined dynamic_lookup $(shell $(LLVM_CONFIG) --ldflags) -lclang-cpp -lLLVM-23

all: carat_extract.dylib

carat_extract.dylib: carat_extract.cpp
	$(CXX) $(CXXFLAGS) $< $(LDFLAGS) -o $@

clean:
	rm -f carat_extract.dylib

.PHONY: all clean
