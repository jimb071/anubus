/*
 * libanubus_gl.dylib: hands a game's texture uploads to the Anubus Virtual
 * Display's command ring, so that the host converts the pixels instead of
 * Apple's OpenGL in the emulated processor.
 *
 * Loaded with DYLD_INSERT_LIBRARIES and DYLD_FORCE_FLAT_NAMESPACE=1 (Mac OS
 * X 10.2 has no __interpose section), it defines glTexImage2D,
 * glTexSubImage2D and the calls whose state they depend on; the game's
 * calls bind to these, and these call the real ones in libGL.dylib.
 *
 * For an upload it can take (a 2D texture, 8-bit components in one of the
 * layouts below, no byte swapping, no client storage), it:
 *   1. copies the rows the call reads, as they lie in the game's memory,
 *      into the shared buffer (physically contiguous, mapped from the kext);
 *   2. writes a TEX_IMAGE_2D or TEX_SUB_IMAGE_2D command into the card's
 *      ring there and rings the doorbell (RING_TAIL); the card converts the
 *      pixels, by OpenGL's unpack rules (row length, alignment, skip
 *      pixels; the skipped rows are left out of the copy), into the layout
 *      the texture is kept in (ARGB4444 for the Radeon's 16-bit textures),
 *      at another place in the shared buffer;
 *   3. calls the real function with that buffer in the matching packed
 *      format (GL_BGRA, GL_UNSIGNED_SHORT_4_4_4_4_REV), so OpenGL copies it
 *      as it is.
 * Anything else goes to the real function unchanged, as does every call
 * once the card fails a command (with a note on standard error).
 *
 * Settings (environment): ANUBUS_GL_OFF=1 passes everything through;
 * ANUBUS_GL_DEPTH=32 keeps unsized RGBA textures as ARGB8888 rather than
 * ARGB4444; ANUBUS_GL_MIN=n leaves uploads under n texels to OpenGL
 * (default 256); ANUBUS_GL_LOG=1 prints counts at exit.
 *
 * Written for Mac OS X 10.2 (Jaguar) on PowerPC; not built or run yet
 * (see README.md).
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <mach/mach.h>
#include <mach-o/dyld.h>
#include <IOKit/IOKitLib.h>
#include <libkern/OSByteOrder.h>
#include "AnubusGfx.kext/AnubusGfxShared.h"

/* OpenGL's types and the constants used here, declared rather than taken
 * from <OpenGL/gl.h>: the definitions below must match the game's calls,
 * and Jaguar's headers declare some parameters differently from release
 * to release (GLint or GLenum). */
typedef unsigned int GLenum;
typedef unsigned int GLuint;
typedef unsigned int GLbitfield;
typedef int GLint;
typedef int GLsizei;
typedef float GLfloat;
typedef void GLvoid;

#define GL_TEXTURE_2D 0x0DE1
#define GL_TEXTURE_RECTANGLE_EXT 0x84F5
#define GL_UNPACK_SWAP_BYTES 0x0CF0
#define GL_UNPACK_LSB_FIRST 0x0CF1
#define GL_UNPACK_ROW_LENGTH 0x0CF2
#define GL_UNPACK_SKIP_ROWS 0x0CF3
#define GL_UNPACK_SKIP_PIXELS 0x0CF4
#define GL_UNPACK_ALIGNMENT 0x0CF5
#define GL_UNPACK_CLIENT_STORAGE_APPLE 0x85B2
#define GL_CLIENT_PIXEL_STORE_BIT 0x00000001
#define GL_TEXTURE0 0x84C0
#define GL_UNSIGNED_BYTE 0x1401
#define GL_UNSIGNED_INT_8_8_8_8 0x8035
#define GL_UNSIGNED_INT_8_8_8_8_REV 0x8367
#define GL_UNSIGNED_SHORT_4_4_4_4_REV 0x8365
#define GL_UNSIGNED_SHORT_1_5_5_5_REV 0x8366
#define GL_UNSIGNED_SHORT_5_6_5 0x8363
#define GL_RGB 0x1907
#define GL_RGBA 0x1908
#define GL_BGRA 0x80E1
#define GL_LUMINANCE 0x1909
#define GL_LUMINANCE_ALPHA 0x190A
#define GL_RGB5 0x8050
#define GL_RGB8 0x8051
#define GL_RGBA4 0x8056
#define GL_RGB5_A1 0x8057
#define GL_RGBA8 0x8058

/* ---- The real functions ------------------------------------------- */

typedef void (*TexImage2D)(GLenum, GLint, GLint, GLsizei, GLsizei, GLint,
                           GLenum, GLenum, const GLvoid *);
typedef void (*TexSubImage2D)(GLenum, GLint, GLint, GLint, GLsizei, GLsizei,
                              GLenum, GLenum, const GLvoid *);
typedef void (*CompressedTexImage2D)(GLenum, GLint, GLenum, GLsizei, GLsizei,
                                     GLint, GLsizei, const GLvoid *);
typedef void (*BindTexture)(GLenum, GLuint);
typedef void (*DeleteTextures)(GLsizei, const GLuint *);
typedef void (*ActiveTexture)(GLenum);
typedef void (*PixelStorei)(GLenum, GLint);
typedef void (*PixelStoref)(GLenum, GLfloat);
typedef void (*PushClientAttrib)(GLbitfield);
typedef void (*PopClientAttrib)(void);

static struct {
    TexImage2D texImage2D;
    TexSubImage2D texSubImage2D;
    CompressedTexImage2D compressedTexImage2DARB;
    BindTexture bindTexture;
    DeleteTextures deleteTextures;
    ActiveTexture activeTexture;
    ActiveTexture activeTextureARB;
    PixelStorei pixelStorei;
    PixelStoref pixelStoref;
    PushClientAttrib pushClientAttrib;
    PopClientAttrib popClientAttrib;
} real;

static const char *const kLibraries[] = {
    "/System/Library/Frameworks/OpenGL.framework/Versions/A/Libraries/libGL.dylib",
    "/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL",
};

/* A real function, by its C name, from OpenGL's own image (not by the
 * flat namespace, which would find the one in this library). */
static void *lookup(const char *name, int required)
{
    char symbol[96];
    unsigned i;
    snprintf(symbol, sizeof symbol, "_%s", name);
    for (i = 0; i < sizeof kLibraries / sizeof *kLibraries; i++) {
        const struct mach_header *image =
            NSAddImage(kLibraries[i], NSADDIMAGE_OPTION_RETURN_ON_ERROR);
        NSSymbol s;
        if (!image)
            continue;
        s = NSLookupSymbolInImage(
            image, symbol,
            NSLOOKUPSYMBOLINIMAGE_OPTION_BIND |
                NSLOOKUPSYMBOLINIMAGE_OPTION_RETURN_ON_ERROR);
        if (s)
            return NSAddressOfSymbol(s);
    }
    if (required) {
        fprintf(stderr, "anubus_gl: OpenGL has no %s\n", name);
        abort();
    }
    return 0;
}

static void find_real(void)
{
    if (real.texImage2D)
        return;
    real.texSubImage2D = (TexSubImage2D)lookup("glTexSubImage2D", 1);
    real.compressedTexImage2DARB =
        (CompressedTexImage2D)lookup("glCompressedTexImage2DARB", 0);
    real.bindTexture = (BindTexture)lookup("glBindTexture", 1);
    real.deleteTextures = (DeleteTextures)lookup("glDeleteTextures", 1);
    real.activeTexture = (ActiveTexture)lookup("glActiveTexture", 0);
    real.activeTextureARB = (ActiveTexture)lookup("glActiveTextureARB", 0);
    real.pixelStorei = (PixelStorei)lookup("glPixelStorei", 1);
    real.pixelStoref = (PixelStoref)lookup("glPixelStoref", 1);
    real.pushClientAttrib = (PushClientAttrib)lookup("glPushClientAttrib", 1);
    real.popClientAttrib = (PopClientAttrib)lookup("glPopClientAttrib", 1);
    /* Last: its being set says the rest are. */
    real.texImage2D = (TexImage2D)lookup("glTexImage2D", 1);
}

/* ---- What the game set --------------------------------------------- */

typedef struct {
    GLint rowLength, skipRows, skipPixels, alignment;
    GLint swapBytes, lsbFirst, clientStorage;
} Unpack;

static const Unpack kUnpackDefault = {0, 0, 0, 4, 0, 0, 0};
static Unpack unpack = {0, 0, 0, 4, 0, 0, 0};

#define kStackDepth 16
static struct {
    GLbitfield mask;
    Unpack unpack;
} stack[kStackDepth];
static int depth;

#define kUnits 8
static GLuint bound[kUnits]; /* each unit's 2D texture */
static int unit;

/* The internal format each texture name was last given, so that a later
 * glTexSubImage2D converts to the layout the texture is kept in. Open
 * addressing; a name not found is passed through. */
#define kTextures 4096
static struct {
    GLuint name; /* 0: free */
    GLint internal;
} textures[kTextures];

static int texture_slot(GLuint name, int insert)
{
    unsigned h = (name * 2654435761u) % kTextures, n;
    for (n = 0; n < kTextures; n++, h = (h + 1) % kTextures) {
        if (textures[h].name == name)
            return (int)h;
        if (textures[h].name == 0)
            return insert ? (int)h : -1;
    }
    return -1;
}

static void remember(GLuint name, GLint internal)
{
    int s;
    if (name == 0)
        return;
    s = texture_slot(name, 1);
    if (s >= 0) {
        textures[s].name = name;
        textures[s].internal = internal;
    }
}

static void forget(GLuint name)
{
    /* Deleting from open addressing: take the entry out and put back the
     * ones after it in its run. */
    int s = texture_slot(name, 0), next;
    if (s < 0)
        return;
    textures[s].name = 0;
    for (next = (s + 1) % kTextures; textures[next].name != 0;
         next = (next + 1) % kTextures) {
        GLuint n = textures[next].name;
        GLint i = textures[next].internal;
        textures[next].name = 0;
        remember(n, i);
    }
}

/* ---- The card --------------------------------------------------------- */

static int state; /* 0 not tried, 1 open, -1 not there or failed */
static io_connect_t connection;
static volatile UInt32 *registers;
static UInt8 *shared;
static UInt32 sharedPhysical;
static GLint minTexels = 256;
static int depth32, logging;
static unsigned long converted, passed;

static void report(void)
{
    fprintf(stderr, "anubus_gl: %lu uploads converted by the card, %lu passed to OpenGL\n",
            converted, passed);
}

static void write_register(UInt32 offset, UInt32 value)
{
    registers[offset / 4] = OSSwapHostToLittleInt32(value);
    __asm__ __volatile__("eieio");
}

static UInt32 read_register(UInt32 offset)
{
    return OSSwapLittleToHostInt32(registers[offset / 4]);
}

static void give_up(const char *why)
{
    fprintf(stderr, "anubus_gl: %s; leaving textures to OpenGL\n", why);
    state = -1;
}

static int open_card(void)
{
    mach_port_t master;
    io_iterator_t found;
    io_service_t service;
    vm_address_t address;
    vm_size_t size;
    UInt32 physical = 0, bytes = 0, version = 0;
    const char *e;

    if (state)
        return state > 0;
    state = -1;
    if ((e = getenv("ANUBUS_GL_OFF")) && *e == '1')
        return 0;
    if ((e = getenv("ANUBUS_GL_DEPTH")))
        depth32 = atoi(e) == 32;
    if ((e = getenv("ANUBUS_GL_MIN")))
        minTexels = atoi(e);
    if ((e = getenv("ANUBUS_GL_LOG")) && *e == '1') {
        logging = 1;
        atexit(report);
    }
    if (IOMasterPort(MACH_PORT_NULL, &master) != KERN_SUCCESS)
        return 0;
    if (IOServiceGetMatchingServices(master, IOServiceMatching("AnubusGfxService"),
                                     &found) != KERN_SUCCESS)
        return 0;
    service = IOIteratorNext(found);
    IOObjectRelease(found);
    if (!service) {
        fprintf(stderr, "anubus_gl: no AnubusGfx kext (kextload it first)\n");
        return 0;
    }
    if (IOServiceOpen(service, mach_task_self(), 0, &connection) != KERN_SUCCESS) {
        IOObjectRelease(service);
        fprintf(stderr, "anubus_gl: the card's ring is in use by another task\n");
        return 0;
    }
    IOObjectRelease(service);
    if (IOConnectMethodScalarIScalarO(connection, kAnubusMethodGetInfo, 0, 3,
                                      &physical, &bytes, &version) != KERN_SUCCESS ||
        bytes < kAnubusSharedBytes) {
        IOServiceClose(connection);
        return 0;
    }
    if (IOConnectMapMemory(connection, kAnubusMemoryRegisters, mach_task_self(),
                           &address, &size, kIOMapAnywhere) != KERN_SUCCESS) {
        IOServiceClose(connection);
        return 0;
    }
    registers = (volatile UInt32 *)address;
    if (IOConnectMapMemory(connection, kAnubusMemoryShared, mach_task_self(),
                           &address, &size, kIOMapAnywhere) != KERN_SUCCESS) {
        IOServiceClose(connection);
        return 0;
    }
    shared = (UInt8 *)address;
    sharedPhysical = physical;
    state = 1;
    return 1;
}

/* One texture command through the ring, waited for. The card carries out
 * the ring when the doorbell is written, so it is done when the write is. */
static int run_command(UInt32 op, const UInt32 *args)
{
    UInt32 *ring = (UInt32 *)shared, status;
    int i;
    /* (Words in the guest's byte order: this processor's.) */
    ring[0] = op << 24 | kAnubusTexWords;
    for (i = 0; i < kAnubusTexWords - 1; i++)
        ring[1 + i] = args[i];
    /* Empty the ring (and clear an old error), then the doorbell; the
     * ring's words reach memory before the card is told of them. */
    __asm__ __volatile__("sync");
    write_register(kAnubusRegRingHead, 0);
    write_register(kAnubusRegRingTail, 4 * kAnubusTexWords);
    __asm__ __volatile__("sync");
    status = read_register(kAnubusRegRingStatus);
    if (status != 0 || read_register(kAnubusRegRingHead) != 4 * kAnubusTexWords) {
        char why[64];
        snprintf(why, sizeof why, "the card stopped (status %08lx)",
                 (unsigned long)status);
        give_up(why);
        return 0;
    }
    return 1;
}

/* ---- Formats ---------------------------------------------------------- */

/* The card's source code for a format and type, or -1. */
static int source_format(GLenum format, GLenum type)
{
    if (type == GL_UNSIGNED_BYTE) {
        switch (format) {
        case GL_RGBA: return kAnubusSrcRGBA8;
        case GL_BGRA: return kAnubusSrcBGRA8;
        case GL_RGB: return kAnubusSrcRGB8;
        case GL_LUMINANCE: return kAnubusSrcL8;
        case GL_LUMINANCE_ALPHA: return kAnubusSrcLA8;
        }
    }
    /* Packed into a word, on a big-endian processor. */
    if (type == GL_UNSIGNED_INT_8_8_8_8_REV && format == GL_BGRA)
        return kAnubusSrcARGB8;
    if (type == GL_UNSIGNED_INT_8_8_8_8 && format == GL_RGBA)
        return kAnubusSrcRGBA8;
    return -1;
}

static int source_bytes(int src)
{
    switch (src) {
    case kAnubusSrcRGB8: return 3;
    case kAnubusSrcL8: return 1;
    case kAnubusSrcLA8: return 2;
    default: return 4;
    }
}

/* The layout a texture of this internal format is kept in, or -1 to leave
 * the texture to OpenGL (luminance, compressed, float...). */
static int target_format(GLint internal)
{
    switch (internal) {
    case GL_RGBA4: return kAnubusDstARGB4444;
    case GL_RGB5_A1: return kAnubusDstARGB1555;
    case GL_RGB5: return kAnubusDstRGB565;
    case GL_RGBA8:
    case GL_RGB8: return kAnubusDstARGB8888;
    case GL_RGBA:
    case 4: return depth32 ? kAnubusDstARGB8888 : kAnubusDstARGB4444;
    case GL_RGB:
    case 3: return depth32 ? kAnubusDstARGB8888 : kAnubusDstRGB565;
    }
    return -1;
}

static void target_gl(int dst, GLenum *format, GLenum *type, int *bytes)
{
    switch (dst) {
    case kAnubusDstARGB4444:
        *format = GL_BGRA; *type = GL_UNSIGNED_SHORT_4_4_4_4_REV; *bytes = 2;
        break;
    case kAnubusDstARGB1555:
        *format = GL_BGRA; *type = GL_UNSIGNED_SHORT_1_5_5_5_REV; *bytes = 2;
        break;
    case kAnubusDstRGB565:
        *format = GL_RGB; *type = GL_UNSIGNED_SHORT_5_6_5; *bytes = 2;
        break;
    default:
        *format = GL_BGRA; *type = GL_UNSIGNED_INT_8_8_8_8_REV; *bytes = 4;
        break;
    }
}

/* ---- Uploads ---------------------------------------------------------- */

/* Set the real unpack state, for the converted buffer (rows tight) or the
 * game's own values. */
static void set_unpack(const Unpack *u)
{
    real.pixelStorei(GL_UNPACK_ROW_LENGTH, u->rowLength);
    real.pixelStorei(GL_UNPACK_SKIP_ROWS, u->skipRows);
    real.pixelStorei(GL_UNPACK_SKIP_PIXELS, u->skipPixels);
    real.pixelStorei(GL_UNPACK_ALIGNMENT, u->alignment);
}

/* Whether a call can go to the card; its source and target codes. */
static int takes(GLenum target, GLsizei width, GLsizei height, GLenum format,
                 GLenum type, const GLvoid *pixels, GLint internal, int *src,
                 int *dst)
{
    if (!pixels || width <= 0 || height <= 0)
        return 0;
    if (target != GL_TEXTURE_2D && target != GL_TEXTURE_RECTANGLE_EXT)
        return 0;
    if (unpack.swapBytes || unpack.clientStorage)
        return 0;
    if ((long)width * height < minTexels)
        return 0;
    *src = source_format(format, type);
    *dst = target_format(internal);
    if (*src < 0 || *dst < 0)
        return 0;
    return open_card();
}

/* Convert rows [first, first + count) of the game's picture into the
 * shared buffer; the converted rows' address there, or 0. */
static const UInt8 *convert(UInt32 op, const UInt8 *pixels, int src, int dst,
                            GLsizei width, GLsizei first, GLsizei count,
                            UInt32 stride)
{
    int bpp = source_bytes(src), dbytes;
    GLenum f, t;
    UInt32 args[kAnubusTexWords - 1];
    const UInt8 *from =
        pixels + (unsigned long)(unpack.skipRows + first) * stride;
    UInt32 bytes = (count - 1) * stride + (unpack.skipPixels + width) * bpp;

    target_gl(dst, &f, &t, &dbytes);
    memcpy(shared + kAnubusSourceOffset, from, bytes);
    args[0] = sharedPhysical + kAnubusSourceOffset;
    args[1] = src;
    args[2] = width;
    args[3] = count;
    args[4] = unpack.rowLength;
    args[5] = unpack.alignment;
    args[6] = unpack.skipPixels;
    args[7] = 0; /* the skipped rows were not copied */
    args[8] = sharedPhysical + kAnubusTargetOffset;
    args[9] = width * dbytes;
    args[10] = dst;
    if (!run_command(op, args))
        return 0;
    return shared + kAnubusTargetOffset;
}

/* The game's row stride in bytes, by OpenGL's unpack rules. */
static UInt32 row_stride(int src, GLsizei width)
{
    UInt32 n = unpack.rowLength > 0 ? (UInt32)unpack.rowLength : (UInt32)width;
    UInt32 a = unpack.alignment > 0 ? (UInt32)unpack.alignment : 1;
    return (n * source_bytes(src) + a - 1) / a * a;
}

/* Rows a step can take, by the room in the shared buffer (0: none). */
static GLsizei rows_per_step(int src, int dst, GLsizei width, GLsizei height,
                             UInt32 stride)
{
    GLenum f, t;
    int dbytes;
    UInt32 by_source, by_target;
    target_gl(dst, &f, &t, &dbytes);
    by_source = stride ? kAnubusSourceBytes / stride : 0;
    by_target = kAnubusTargetBytes / ((UInt32)width * dbytes);
    if (by_target < by_source)
        by_source = by_target;
    return (GLsizei)(by_source < (UInt32)height ? by_source : (UInt32)height);
}

/* The sub-image path, also used for a texture too big for one step:
 * converted rows, given to the real glTexSubImage2D with tight rows. */
static int sub_image(UInt32 op, GLenum target, GLint level, GLint xoffset,
                     GLint yoffset, GLsizei width, GLsizei height, int src,
                     int dst, const GLvoid *pixels)
{
    UInt32 stride = row_stride(src, width);
    GLsizei step = rows_per_step(src, dst, width, height, stride), y;
    GLenum f, t;
    int dbytes;
    Unpack tight = kUnpackDefault;
    if (step == 0)
        return 0;
    target_gl(dst, &f, &t, &dbytes);
    tight.alignment = dbytes;
    for (y = 0; y < height; y += step) {
        GLsizei n = height - y < step ? height - y : step;
        const UInt8 *rows =
            convert(op, (const UInt8 *)pixels, src, dst, width, y, n, stride);
        if (!rows) {
            /* Rows already given are overwritten by the caller's pass. */
            set_unpack(&unpack);
            return 0;
        }
        set_unpack(&tight);
        real.texSubImage2D(target, level, xoffset, yoffset + y, width, n, f, t,
                           rows);
    }
    set_unpack(&unpack);
    return 1;
}

void glTexImage2D(GLenum target, GLint level, GLint internalformat,
                  GLsizei width, GLsizei height, GLint border, GLenum format,
                  GLenum type, const GLvoid *pixels)
{
    int src, dst;
    find_real();
    if (target == GL_TEXTURE_2D || target == GL_TEXTURE_RECTANGLE_EXT)
        remember(bound[unit], internalformat);
    if (border == 0 &&
        takes(target, width, height, format, type, pixels, internalformat, &src,
              &dst)) {
        UInt32 stride = row_stride(src, width);
        GLenum f, t;
        int dbytes;
        target_gl(dst, &f, &t, &dbytes);
        if (rows_per_step(src, dst, width, height, stride) == height) {
            /* One step: the texture made from the converted rows. */
            const UInt8 *rows = convert(kAnubusOpTexImage2D,
                                        (const UInt8 *)pixels, src, dst, width,
                                        0, height, stride);
            if (rows) {
                Unpack tight = kUnpackDefault;
                tight.alignment = dbytes;
                set_unpack(&tight);
                real.texImage2D(target, level, internalformat, width, height, 0,
                                f, t, rows);
                set_unpack(&unpack);
                converted++;
                return;
            }
        } else {
            /* Made empty, then filled in steps. */
            real.texImage2D(target, level, internalformat, width, height, 0, f,
                            t, 0);
            if (sub_image(kAnubusOpTexImage2D, target, level, 0, 0, width,
                          height, src, dst, pixels)) {
                converted++;
                return;
            }
        }
    }
    passed++;
    real.texImage2D(target, level, internalformat, width, height, border,
                    format, type, pixels);
}

void glTexSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset,
                     GLsizei width, GLsizei height, GLenum format, GLenum type,
                     const GLvoid *pixels)
{
    int src, dst, s;
    find_real();
    s = texture_slot(bound[unit], 0);
    if (s >= 0 &&
        takes(target, width, height, format, type, pixels,
              textures[s].internal, &src, &dst) &&
        sub_image(kAnubusOpTexSubImage2D, target, level, xoffset, yoffset,
                  width, height, src, dst, pixels)) {
        converted++;
        return;
    }
    passed++;
    real.texSubImage2D(target, level, xoffset, yoffset, width, height, format,
                       type, pixels);
}

/* Compressed textures go to OpenGL as they are (the Radeon takes S3TC); the
 * name is remembered as compressed, so its sub-images pass through too. */
void glCompressedTexImage2DARB(GLenum target, GLint level,
                               GLenum internalformat, GLsizei width,
                               GLsizei height, GLint border, GLsizei imageSize,
                               const GLvoid *data)
{
    find_real();
    if (target == GL_TEXTURE_2D)
        remember(bound[unit], (GLint)internalformat);
    if (!real.compressedTexImage2DARB) {
        fprintf(stderr, "anubus_gl: OpenGL has no glCompressedTexImage2DARB\n");
        return;
    }
    real.compressedTexImage2DARB(target, level, internalformat, width, height,
                                 border, imageSize, data);
}

void glBindTexture(GLenum target, GLuint texture)
{
    find_real();
    if (target == GL_TEXTURE_2D || target == GL_TEXTURE_RECTANGLE_EXT)
        bound[unit] = texture;
    real.bindTexture(target, texture);
}

void glDeleteTextures(GLsizei n, const GLuint *names)
{
    GLsizei i;
    int u;
    find_real();
    for (i = 0; i < n; i++) {
        forget(names[i]);
        for (u = 0; u < kUnits; u++)
            if (bound[u] == names[i])
                bound[u] = 0;
    }
    real.deleteTextures(n, names);
}

static void set_unit(GLenum texture)
{
    int u = (int)texture - GL_TEXTURE0;
    if (u >= 0 && u < kUnits)
        unit = u;
}

void glActiveTexture(GLenum texture)
{
    find_real();
    set_unit(texture);
    if (real.activeTexture)
        real.activeTexture(texture);
    else if (real.activeTextureARB)
        real.activeTextureARB(texture);
}

void glActiveTextureARB(GLenum texture)
{
    find_real();
    set_unit(texture);
    if (real.activeTextureARB)
        real.activeTextureARB(texture);
    else if (real.activeTexture)
        real.activeTexture(texture);
}

static void store(GLenum name, GLint value)
{
    switch (name) {
    case GL_UNPACK_ROW_LENGTH: unpack.rowLength = value; break;
    case GL_UNPACK_SKIP_ROWS: unpack.skipRows = value; break;
    case GL_UNPACK_SKIP_PIXELS: unpack.skipPixels = value; break;
    case GL_UNPACK_ALIGNMENT: unpack.alignment = value; break;
    case GL_UNPACK_SWAP_BYTES: unpack.swapBytes = value; break;
    case GL_UNPACK_LSB_FIRST: unpack.lsbFirst = value; break;
    case GL_UNPACK_CLIENT_STORAGE_APPLE: unpack.clientStorage = value; break;
    }
}

void glPixelStorei(GLenum pname, GLint param)
{
    find_real();
    store(pname, param);
    real.pixelStorei(pname, param);
}

void glPixelStoref(GLenum pname, GLfloat param)
{
    find_real();
    /* OpenGL rounds a float pixel-store value to the nearest integer. */
    store(pname, (GLint)(param + (param < 0 ? -0.5f : 0.5f)));
    real.pixelStoref(pname, param);
}

void glPushClientAttrib(GLbitfield mask)
{
    find_real();
    if (depth < kStackDepth) {
        stack[depth].mask = mask;
        stack[depth].unpack = unpack;
    }
    depth++;
    real.pushClientAttrib(mask);
}

void glPopClientAttrib(void)
{
    find_real();
    if (depth > 0) {
        depth--;
        if (depth < kStackDepth &&
            (stack[depth].mask & GL_CLIENT_PIXEL_STORE_BIT))
            unpack = stack[depth].unpack;
    }
    real.popClientAttrib();
}
