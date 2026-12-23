"""Name Open Firmware code addresses in a Beige G3 RAM dump (g3 example, DUMPRAM=file).

ofsym.py ROM RAM.bin ADDR...        name each virtual address (ff8xxxxx) as token+offset
ofsym.py ROM RAM.bin --bt R19 R30   Forth return-stack backtrace (r19 = top, r30 = pointer)
ofsym.py ROM RAM.bin --tok NAME|HEX print a token's compiled address

The token table (4 bytes per FCode token number) is at physical 0x404000, the
Open Firmware image at physical 0x400000 = virtual 0xff800000.
"""
import struct
import sys
import os
sys.path.insert(0, os.path.dirname(__file__))
import defcode

V2P = 0xFF800000 - 0x400000
TABLE = 0x404000


def load(rom, ram):
    d = open(rom, "rb").read()
    names = defcode.detok(d, 0x326B94, None, None)
    r = open(ram, "rb").read()
    toks = {}
    for t in range(0x1000):
        a = struct.unpack(">I", r[TABLE + 4 * t:TABLE + 4 * t + 4])[0]
        if 0xFF800000 <= a < 0xFFC00000:
            toks.setdefault(a, t)
    return names, r, toks


def name_of(names, toks, addrs, a):
    import bisect
    i = bisect.bisect_right(addrs, a) - 1
    if i < 0:
        return f"{a:08x}"
    base = addrs[i]
    t = toks[base]
    return f"{a:08x} {names.get(t, 'tok_%03x' % t)}+{a - base:x} (tok {t:03x})"


def main():
    names, r, toks = load(sys.argv[1], sys.argv[2])
    addrs = sorted(toks)
    a = sys.argv[3:]
    if a[0] == "--bt":
        top, sp = int(a[1], 16), int(a[2], 16)
        print(name_of(names, toks, addrs, top))
        p = sp - V2P
        for _ in range(int(a[3]) if len(a) > 3 else 40):
            v = struct.unpack(">I", r[p:p + 4])[0]
            p += 4
            if 0xFF800000 <= v < 0xFFC00000:
                print(name_of(names, toks, addrs, v))
            else:
                print(f"{v:08x}")
    elif a[0] == "--tok":
        for x in a[1:]:
            for t, n in names.items():
                if n == x or f"{t:x}" == x:
                    v = struct.unpack(">I", r[TABLE + 4 * t:TABLE + 4 * t + 4])[0]
                    print(f"{n} tok {t:03x} -> {v:08x} (phys {v - V2P & 0xffffffff:x})")
    else:
        for x in a:
            print(name_of(names, toks, addrs, int(x, 16)))


if __name__ == "__main__":
    main()
