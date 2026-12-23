"""Detokenize Open Firmware FCode from a ROM: defcode.py ROM OFFSET [--names OFFSET,...] [--grep WORD] [--raw LEN[,8]]

OFFSET (hex) is the file offset of an FCode header (start0/start1/version1).
Tokens defined with external-token / named-token get their names; names from
earlier blocks can be pulled in with --names (the main Open Firmware block of
the Gossamer ROM is at 0x326b94 and defines the Apple-specific tokens).
Output: one line per token, `OFFSET  text`, with definitions outdented.
"""
import struct
import sys

STD = {
    0x00: "end0", 0x10: "b(lit)", 0x11: "b(')", 0x12: 'b(")', 0x13: "bbranch", 0x14: "b?branch",
    0x15: "b(loop)", 0x16: "b(+loop)", 0x17: "b(do)", 0x18: "b(?do)", 0x19: "i", 0x1A: "j",
    0x1B: "b(leave)", 0x1C: "b(of)", 0x1D: "execute", 0x1E: "+", 0x1F: "-", 0x20: "*", 0x21: "/",
    0x22: "mod", 0x23: "and", 0x24: "or", 0x25: "xor", 0x26: "invert", 0x27: "lshift",
    0x28: "rshift", 0x29: ">>a", 0x2A: "/mod", 0x2B: "u/mod", 0x2C: "negate", 0x2D: "abs",
    0x2E: "min", 0x2F: "max", 0x30: ">r", 0x31: "r>", 0x32: "r@", 0x33: "exit", 0x34: "0=",
    0x35: "0<>", 0x36: "0<", 0x37: "0<=", 0x38: "0>", 0x39: "0>=", 0x3A: "<", 0x3B: ">",
    0x3C: "=", 0x3D: "<>", 0x3E: "u>", 0x3F: "u<=", 0x40: "u<", 0x41: "u>=", 0x42: ">=",
    0x43: "<=", 0x44: "between", 0x45: "within", 0x46: "drop", 0x47: "dup", 0x48: "over",
    0x49: "swap", 0x4A: "rot", 0x4B: "-rot", 0x4C: "tuck", 0x4D: "nip", 0x4E: "pick",
    0x4F: "roll", 0x50: "?dup", 0x51: "depth", 0x52: "2drop", 0x53: "2dup", 0x54: "2over",
    0x55: "2swap", 0x56: "2rot", 0x57: "2/", 0x58: "u2/", 0x59: "2*", 0x5A: "/c", 0x5B: "/w",
    0x5C: "/l", 0x5D: "/n", 0x5E: "ca+", 0x5F: "wa+", 0x60: "la+", 0x61: "na+", 0x62: "char+",
    0x63: "wa1+", 0x64: "la1+", 0x65: "cell+", 0x66: "chars", 0x67: "/w*", 0x68: "/l*",
    0x69: "cells", 0x6A: "on", 0x6B: "off", 0x6C: "+!", 0x6D: "@", 0x6E: "l@", 0x6F: "w@",
    0x70: "<w@", 0x71: "c@", 0x72: "!", 0x73: "l!", 0x74: "w!", 0x75: "c!", 0x76: "2@",
    0x77: "2!", 0x78: "move", 0x79: "fill", 0x7A: "comp", 0x7B: "noop", 0x7C: "lwsplit",
    0x7D: "wljoin", 0x7E: "lbsplit", 0x7F: "bljoin", 0x80: "wbflip", 0x81: "upc", 0x82: "lcc",
    0x83: "pack", 0x84: "count", 0x85: "body>", 0x86: ">body", 0x87: "fcode-revision",
    0x88: "span", 0x89: "unloop", 0x8A: "expect", 0x8B: "alloc-mem", 0x8C: "free-mem",
    0x8D: "key?", 0x8E: "key", 0x8F: "emit", 0x90: "type", 0x91: "(cr", 0x92: "cr", 0x93: "#out",
    0x94: "#line", 0x95: "hold", 0x96: "<#", 0x97: "u#>", 0x98: "sign", 0x99: "u#", 0x9A: "u#s",
    0x9B: "u.", 0x9C: "u.r", 0x9D: ".", 0x9E: ".r", 0x9F: ".s", 0xA0: "base", 0xA1: "convert",
    0xA2: "$number", 0xA3: "digit", 0xA4: "-1", 0xA5: "0", 0xA6: "1", 0xA7: "2", 0xA8: "3",
    0xA9: "bl", 0xAA: "bs", 0xAB: "bell", 0xAC: "bounds", 0xAD: "here", 0xAE: "aligned",
    0xAF: "wbsplit", 0xB0: "bwjoin", 0xB1: "b(<mark)", 0xB2: "b(>resolve)",
    0xB3: "set-token-table", 0xB4: "set-table", 0xB5: "new-token", 0xB6: "named-token",
    0xB7: "b(:)", 0xB8: "b(value)", 0xB9: "b(variable)", 0xBA: "b(constant)", 0xBB: "b(create)",
    0xBC: "b(defer)", 0xBD: "b(buffer:)", 0xBE: "b(field)", 0xBF: "b(code)", 0xC0: "instance",
    0xC2: "b(;)", 0xC3: "b(to)", 0xC4: "b(case)", 0xC5: "b(endcase)", 0xC6: "b(endof)",
    0xC7: "#", 0xC8: "#s", 0xC9: "#>", 0xCA: "external-token", 0xCB: "$find", 0xCC: "offset16",
    0xCD: "evaluate", 0xD0: "c,", 0xD1: "w,", 0xD2: "l,", 0xD3: ",", 0xD4: "um*", 0xD5: "um/mod",
    0xD8: "d+", 0xD9: "d-", 0xDA: "get-token", 0xDB: "set-token", 0xDC: "state",
    0xDD: "compile,", 0xDE: "behavior", 0xF0: "start0", 0xF1: "start1", 0xF2: "start2",
    0xF3: "start4", 0xFC: "ferror", 0xFD: "version1", 0xFE: "4-byte-id", 0xFF: "end1",
    0x102: "my-address", 0x103: "my-space", 0x105: "free-virtual", 0x10F: "my-params",
    0x110: "property", 0x111: "encode-int", 0x112: "encode+", 0x113: "encode-phys",
    0x114: "encode-string", 0x115: "encode-bytes", 0x116: "reg", 0x117: "intr", 0x118: "driver",
    0x119: "model", 0x11A: "device-type", 0x11B: "parse-2int", 0x11C: "is-install",
    0x11D: "is-remove", 0x11E: "is-selftest", 0x11F: "new-device", 0x120: "diagnostic-mode?",
    0x121: "display-status", 0x122: "memory-test-suite", 0x124: "mask", 0x125: "get-msecs",
    0x126: "ms", 0x127: "finish-device", 0x128: "decode-phys", 0x12B: "interpose",
    0x130: "map-low", 0x131: "sbus-intr>cpu", 0x150: "#lines", 0x151: "#columns",
    0x152: "line#", 0x153: "column#", 0x154: "inverse?", 0x155: "inverse-screen?",
    0x157: "draw-character", 0x158: "reset-screen", 0x159: "toggle-cursor",
    0x15A: "erase-screen", 0x15B: "blink-screen", 0x15C: "invert-screen",
    0x15D: "insert-characters", 0x15E: "delete-characters", 0x15F: "insert-lines",
    0x160: "delete-lines", 0x161: "draw-logo", 0x162: "frame-buffer-adr", 0x163: "screen-height",
    0x164: "screen-width", 0x165: "window-top", 0x166: "window-left", 0x16A: "default-font",
    0x16B: "set-font", 0x16C: "char-height", 0x16D: "char-width", 0x16E: ">font",
    0x16F: "fontbytes", 0x180: "fb8-draw-character", 0x181: "fb8-reset-screen",
    0x182: "fb8-toggle-cursor", 0x183: "fb8-erase-screen", 0x184: "fb8-blink-screen",
    0x185: "fb8-invert-screen", 0x186: "fb8-insert-characters", 0x187: "fb8-delete-characters",
    0x188: "fb8-insert-lines", 0x189: "fb8-delete-lines", 0x18A: "fb8-draw-logo",
    0x18B: "fb8-install", 0x201: "device-name", 0x202: "my-args", 0x203: "my-self",
    0x204: "find-package", 0x205: "open-package", 0x206: "close-package", 0x207: "find-method",
    0x208: "call-package", 0x209: "$call-parent", 0x20A: "my-parent", 0x20B: "ihandle>phandle",
    0x20D: "my-unit", 0x20E: "$call-method", 0x20F: "$open-package", 0x210: "processor-type",
    0x211: "firmware-version", 0x212: "fcode-version", 0x213: "alarm", 0x214: "(is-user-word)",
    0x215: "suspend-fcode", 0x216: "abort", 0x217: "catch", 0x218: "throw", 0x219: "user-abort",
    0x21A: "get-my-property", 0x21B: "decode-int", 0x21C: "decode-string",
    0x21D: "get-inherited-property", 0x21E: "delete-property", 0x21F: "get-package-property",
    0x220: "cpeek", 0x221: "wpeek", 0x222: "lpeek", 0x223: "cpoke", 0x224: "wpoke",
    0x225: "lpoke", 0x226: "lwflip", 0x227: "lbflip", 0x228: "lbflips", 0x230: "rb@",
    0x231: "rb!", 0x232: "rw@", 0x233: "rw!", 0x234: "rl@", 0x235: "rl!", 0x236: "wbflips",
    0x237: "lwflips", 0x238: "probe", 0x239: "probe-virtual", 0x23B: "child", 0x23C: "peer",
    0x23D: "next-property", 0x23E: "byte-load", 0x23F: "set-args", 0x240: "left-parse-string",
}


def detok(d, start, names=None, out=None, raw=None):
    """Walk one FCode program; returns {token: name}. `out` is a list of lines or None.
    `raw` = (length, 16-bit offsets?) for code without an FCode header (the
    ROM's built-in files that follow a 16-byte file header directly)."""
    names = dict(STD) if names is None else names
    p = start
    if raw is not None:
        end = start + raw[0]
        off16 = raw[1]
    else:
        ln = struct.unpack(">I", d[p + 4:p + 8])[0]
        end = start + ln
        # version1 programs use 8-bit branch offsets, start0-start4 16-bit ones.
        off16 = d[start] != 0xFD
        p += 8
    depth = 0

    def emit(at, text):
        if out is not None:
            out.append(f"{at:06x}  {'    ' * depth}{text}")

    def tok():
        nonlocal p
        t = d[p]
        p += 1
        if 1 <= t <= 0x0F:
            t = (t << 8) | d[p]
            p += 1
        return t

    def offset():
        nonlocal p
        if off16:
            v = struct.unpack(">h", d[p:p + 2])[0]
            p += 2
        else:
            v = struct.unpack(">b", d[p:p + 1])[0]
            p += 1
        return v

    def name(t):
        return names.get(t, f"tok_{t:03x}")

    while p < end:
        at = p
        t = tok()
        n = name(t)
        if t in (0x00, 0xFF):
            emit(at, n)
            break
        if t == 0x10:
            v = struct.unpack(">I", d[p:p + 4])[0]
            p += 4
            emit(at, f"{v:x}")
        elif t == 0x12:
            c = d[p]
            s = d[p + 1:p + 1 + c]
            p += 1 + c
            emit(at, '" ' + s.decode("latin-1").replace("\n", "\\n").replace("\r", "\\r") + '"')
        elif t in (0x11, 0xC3):
            x = tok()
            emit(at, f"{'[\x27]' if t == 0x11 else 'to'} {name(x)}")
        elif t in (0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x1C, 0xC6, 0x1B):
            if t == 0x1B:
                emit(at, n)
            else:
                o = offset()
                emit(at, f"{n} -> {at + 1 + o:06x}")
        elif t == 0xCC:
            off16 = True
            emit(at, n)
        elif t in (0xB5, 0xB6, 0xCA):
            nm = None
            if t != 0xB5:
                c = d[p]
                nm = d[p + 1:p + 1 + c].decode("latin-1")
                p += 1 + c
            x = tok()
            if nm is not None:
                names[x] = nm
            kind = tok()
            k = name(kind)
            depth = 0
            extra = ""
            if kind == 0xBE or kind == 0xB8 or kind == 0xBA or kind == 0xBD or kind == 0xB9:
                pass
            emit(at, f"\n{at:06x}  {k} {name(x)}  \\ token {x:03x}{extra}")
            if kind == 0xB7:
                depth = 1
        elif t == 0xC2:
            emit(at, ";")
            depth = 0
        else:
            emit(at, n)
    return names


def main():
    a = sys.argv[1:]
    d = open(a[0], "rb").read()
    start = int(a[1], 16)
    names = dict(STD)
    grep = None
    raw = None
    i = 2
    while i < len(a):
        if a[i] == "--names":
            for o in a[i + 1].split(","):
                detok(d, int(o, 16), names, None)
            # Tokens from 0x800 up are reused by every package: drop those names.
            names = {t: n for t, n in names.items() if t < 0x800}
            i += 2
        elif a[i] == "--grep":
            grep = a[i + 1]
            i += 2
        elif a[i] == "--raw":
            # --raw LEN[,8]: headerless code of LEN (hex) bytes; ",8" = 8-bit offsets.
            parts = a[i + 1].split(",")
            raw = (int(parts[0], 16), not (len(parts) > 1 and parts[1] == "8"))
            i += 2
        else:
            i += 1
    out = []
    detok(d, start, names, out, raw)
    text = "\n".join(out)
    if grep:
        # Print the definitions whose header or body mentions the word.
        for block in text.split("\n\n"):
            if grep in block:
                print(block)
                print()
    else:
        sys.stdout.write(text + "\n")


if __name__ == "__main__":
    main()
