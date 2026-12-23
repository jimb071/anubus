/*
 * AnubusGfxShared.h: what the kext (AnubusGfxService, AnubusGfxUserClient)
 * and libanubus_gl.dylib agree on. The card's own registers and commands
 * are described in crates/mac-devices/src/anubus_gfx/ring.rs and
 * docs/anubus-display.md.
 */
#ifndef ANUBUS_GFX_SHARED_H
#define ANUBUS_GFX_SHARED_H

/* The card on the PCI bus: vendor 414E ("AN"), device 4758 ("GX"). */
#define kAnubusGfxVendor 0x414E
#define kAnubusGfxDevice 0x4758
/* What the ID register reads. */
#define kAnubusGfxID 0x414E4758
/* The ring appeared in card version 2. */
#define kAnubusGfxRingVersion 2
#define kAnubusGfxCapRing 4

/* Register offsets in BAR 1 (32-bit, little-endian). */
#define kAnubusRegID 0x00
#define kAnubusRegVersion 0x04
#define kAnubusRegCaps 0x08
#define kAnubusRegRingBase 0x80
#define kAnubusRegRingSize 0x84
#define kAnubusRegRingHead 0x88
#define kAnubusRegRingTail 0x8C
#define kAnubusRegRingStatus 0x90
#define kAnubusRegRingDone 0x94

/* Ring commands: a header word (op << 24 | words, header included), then
 * the arguments, big-endian (the guest's own order). */
#define kAnubusOpNop 0x00
#define kAnubusOpTexImage2D 0x10
#define kAnubusOpTexSubImage2D 0x11
#define kAnubusTexWords 12

/* Texture command source formats (TexSource in ring.rs). */
enum {
    kAnubusSrcRGBA8 = 0, /* GL_RGBA, GL_UNSIGNED_BYTE */
    kAnubusSrcBGRA8 = 1, /* GL_BGRA, GL_UNSIGNED_BYTE */
    kAnubusSrcARGB8 = 2, /* GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV */
    kAnubusSrcRGB8 = 3,  /* GL_RGB, GL_UNSIGNED_BYTE */
    kAnubusSrcL8 = 4,    /* GL_LUMINANCE, GL_UNSIGNED_BYTE */
    kAnubusSrcLA8 = 5    /* GL_LUMINANCE_ALPHA, GL_UNSIGNED_BYTE */
};

/* Texture command target layouts (TexTarget in ring.rs). */
enum {
    kAnubusDstARGB4444 = 0, /* GL_BGRA, GL_UNSIGNED_SHORT_4_4_4_4_REV */
    kAnubusDstARGB1555 = 1, /* GL_BGRA, GL_UNSIGNED_SHORT_1_5_5_5_REV */
    kAnubusDstRGB565 = 2,   /* GL_RGB, GL_UNSIGNED_SHORT_5_6_5 */
    kAnubusDstARGB8888 = 3  /* GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV */
};

/* IOConnectMapMemory types. */
enum {
    /* The card's register window (BAR 1), uncached. */
    kAnubusMemoryRegisters = 0,
    /* The shared buffer: physically contiguous, wired. The ring is its
     * first kAnubusRingBytes; the rest is the staging area the dylib
     * copies a game's pixels into and the card writes converted texels to. */
    kAnubusMemoryShared = 1
};

/* The shared buffer's layout. */
#define kAnubusSharedBytes (4 * 1024 * 1024)
#define kAnubusRingBytes (64 * 1024)
#define kAnubusSourceOffset kAnubusRingBytes
#define kAnubusSourceBytes (2 * 1024 * 1024)
#define kAnubusTargetOffset (kAnubusSourceOffset + kAnubusSourceBytes)
#define kAnubusTargetBytes (kAnubusSharedBytes - kAnubusTargetOffset)

/* External methods (IOConnectMethodScalarIScalarO selectors). */
enum {
    /* No inputs; outputs: the shared buffer's physical address, its size,
     * the card's version. */
    kAnubusMethodGetInfo = 0,
    /* No inputs or outputs: point the card's ring at the shared buffer
     * again (RING_BASE, RING_SIZE) and empty it. */
    kAnubusMethodResetRing = 1,
    kAnubusMethodCount = 2
};

#endif
