# Builds libanubus_gl.dylib and AnubusGfx.kext on Mac OS X 10.2 (Jaguar)
# with the December 2002 Developer Tools (gcc 3.1). See README.md.

CC = cc
CXX = c++
KERNEL_HEADERS = /System/Library/Frameworks/Kernel.framework/Headers

DYLIB = libanubus_gl.dylib
DYLIB_FLAGS = -arch ppc -dynamiclib -install_name "@executable_path/libanubus_gl.dylib" -framework OpenGL
DYLIB_LIBS = -framework IOKit -framework CoreFoundation

KEXT = AnubusGfx.kext
KEXT_BINARY = build/$(KEXT)/Contents/MacOS/AnubusGfx
KEXT_SOURCES = $(KEXT)/AnubusGfxService.cpp $(KEXT)/AnubusGfxUserClient.cpp
KEXT_OBJECTS = build/AnubusGfxService.o build/AnubusGfxUserClient.o build/kmod_info.o
KEXT_FLAGS = -arch ppc -mkernel -fno-rtti -fno-exceptions -D__KERNEL__ \
	-DKERNEL -DKERNEL_PRIVATE -DDRIVER_PRIVATE -DAPPLE -DNeXT \
	-I$(KERNEL_HEADERS) -I$(KERNEL_HEADERS)/bsd -O2 -Wall
# libkmodc++ supplies _start and _stop for a C++ kext (constructors, class
# registration); libkmod and libcc_kext as asked.
KEXT_LINK = -arch ppc -static -nostdlib -r -lkmodc++ -lkmod -lcc_kext

INSTALL_DIR = /System/Library/Extensions

.PHONY: all dylib kext install-kext unload-kext clean

all: dylib kext

dylib: $(DYLIB)

$(DYLIB): shim.c $(KEXT)/AnubusGfxShared.h
	$(CC) $(DYLIB_FLAGS) -O2 -Wall -o $@ shim.c $(DYLIB_LIBS)

kext: $(KEXT_BINARY)

build/%.o: $(KEXT)/%.cpp $(KEXT)/AnubusGfxShared.h $(KEXT)/AnubusGfxService.h $(KEXT)/AnubusGfxUserClient.h
	mkdir -p build
	$(CXX) $(KEXT_FLAGS) -c -o $@ $<

build/kmod_info.o: $(KEXT)/kmod_info.c
	mkdir -p build
	$(CC) -arch ppc -mkernel -D__KERNEL__ -DKERNEL -I$(KERNEL_HEADERS) -c -o $@ $<

# The bundle as it is installed: Info.plist and the binary only.
$(KEXT_BINARY): $(KEXT_OBJECTS) $(KEXT)/Contents/Info.plist
	mkdir -p build/$(KEXT)/Contents/MacOS
	cp $(KEXT)/Contents/Info.plist build/$(KEXT)/Contents/Info.plist
	$(CXX) -o $@ $(KEXT_OBJECTS) $(KEXT_LINK)

# As root (sudo make install-kext).
install-kext: kext
	rm -rf $(INSTALL_DIR)/$(KEXT)
	cp -R build/$(KEXT) $(INSTALL_DIR)/
	chown -R root:wheel $(INSTALL_DIR)/$(KEXT)
	chmod -R go-w $(INSTALL_DIR)/$(KEXT)
	kextcache -e
	kextload -v $(INSTALL_DIR)/$(KEXT)

unload-kext:
	kextunload -b org.anubus.AnubusGfx

clean:
	rm -rf build $(DYLIB)
