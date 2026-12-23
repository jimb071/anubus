#!/usr/bin/env python3
"""Disassemble a PowerPC PEF code fragment (a Mac OS shared library, native
driver or component: 'nlib', 'ndrv', 'nift' resources, or a container found
in a disk image by its "Joy!peffpwpc" tag).

    python scripts/pefdis.py FILE OFFSET OUT [TOC]

FILE is the container or anything that holds it at OFFSET (hex). Writes
OUT.asm (labels from the export table; calls through import glue named as
`CALL Symbol`; TOC-relative loads and strings annotated), OUT.code and
OUT.data (the sections, pattern-initialized data unpacked) and prints one
line `OUT <first 64 code bytes in hex> <code length>` for the `PPCFIND`
option of the `g3` example, which follows the fragment once the Mac OS has
loaded it. TOC (hex) overrides the TOC base (data offset r2 points at),
which is otherwise taken from an exported transition vector or guessed from
the import glue. Needs capstone.
"""
import re
import struct
import sys

from capstone import CS_ARCH_PPC, CS_MODE_32, CS_MODE_BIG_ENDIAN, Cs


def unpack_pattern(p, total):
    """Pattern-initialized data (section kind 2)."""
    out = bytearray()
    i = 0

    def arg():
        nonlocal i
        v = 0
        while True:
            b = p[i]
            i += 1
            v = (v << 7) | (b & 0x7F)
            if not b & 0x80:
                return v

    while i < len(p):
        b = p[i]
        i += 1
        op, count = b >> 5, b & 31
        if count == 0:
            count = arg()
        if op == 0:
            out += bytes(count)
        elif op == 1:
            out += p[i:i + count]
            i += count
        elif op == 2:
            repeat = arg() + 1
            out += p[i:i + count] * repeat
            i += count
        elif op in (3, 4):
            custom, repeat = arg(), arg()
            common = bytes(count)
            if op == 3:
                common = p[i:i + count]
                i += count
            for _ in range(repeat):
                out += common + p[i:i + custom]
                i += custom
            out += common
        else:
            raise SystemExit('unknown pattern opcode %d' % op)
    return bytes(out) + bytes(max(0, total - len(out)))


def relocated_imports(loader, header, imports):
    """{data offset: imported symbol} from the relocation instructions."""
    n_lib, n_imp, n_sec, reloc_off = header[6], header[7], header[8], header[9]
    at = {}
    heads = 56 + 24 * n_lib + 4 * n_imp
    for r in range(n_sec):
        _, _, count, first = struct.unpack('>HHII', loader[heads + 12 * r:heads + 12 * r + 12])
        words = struct.unpack('>%dH' % count,
                              loader[reloc_off + first:reloc_off + first + 2 * count])
        addr = imp = i = 0
        repeat = None
        while i < len(words):
            w = words[i]
            i += 1
            if w >> 14 == 0:                      # skip, then data-section words
                addr += ((w >> 6) & 0xFF) * 4 + (w & 0x3F) * 4
            elif w >> 13 == 2:                    # runs
                sub, run = (w >> 9) & 15, (w & 0x1FF) + 1
                if sub == 5:
                    for _ in range(run):
                        at[addr] = imports[imp]
                        imp += 1
                        addr += 4
                else:
                    addr += run * {0: 4, 1: 4, 2: 12, 3: 8, 4: 8}.get(sub, 4)
            elif w >> 13 == 3:                    # small index
                sub, idx = (w >> 9) & 15, w & 0x1FF
                if sub == 0:
                    at[addr] = imports[idx]
                    imp = idx + 1
                    addr += 4
                elif sub == 3:
                    addr += 4
            elif w >> 12 == 8:
                addr += (w & 0xFFF) + 1
            elif w >> 12 == 9:                    # repeat the last blocks
                blocks, times = ((w >> 8) & 15) + 1, (w & 0xFF) + 1
                if repeat is None or repeat[0] != i:
                    repeat = [i, times]
                if repeat[1] > 0:
                    repeat[1] -= 1
                    i -= blocks + 1
                else:
                    repeat = None
            elif w >> 10 == 0x28:
                addr = ((w & 0x3FF) << 16) | words[i]
                i += 1
            elif w >> 10 == 0x29:
                idx = ((w & 0x3FF) << 16) | words[i]
                i += 1
                at[addr] = imports[idx]
                imp = idx + 1
                addr += 4
            elif w >> 10 in (0x2C, 0x2D):
                i += 1
            else:
                break
    return at


def main():
    if len(sys.argv) < 4:
        raise SystemExit(__doc__)
    with open(sys.argv[1], 'rb') as f:
        f.seek(int(sys.argv[2], 16))
        d = f.read(0x100000)
    if d[:12] != b'Joy!peffpwpc':
        raise SystemExit('no PowerPC PEF container there')
    out = sys.argv[3]
    code = data = loader = None
    for i in range(struct.unpack('>H', d[32:34])[0]):
        _, _, total, _, packed, off, kind, _, _, _ = struct.unpack(
            '>iIIIIIBBBB', d[40 + 28 * i:68 + 28 * i])
        raw = d[off:off + packed]
        if kind == 0:
            code = raw
        elif kind == 1:
            data = raw + bytes(total - len(raw))
        elif kind == 2:
            data = unpack_pattern(raw, total)
        elif kind == 4:
            loader = raw
    header = struct.unpack('>iIiIiIIIIIIIII', loader[:56])
    main_sec, main_off, n_lib, n_imp = header[0], header[1], header[6], header[7]
    strings, hash_off, hash_pow, n_exp = header[10], header[11], header[12], header[13]

    def cstr(o):
        return loader[strings + o:loader.index(b'\0', strings + o)].decode('mac_roman')

    libs = [cstr(struct.unpack('>I', loader[56 + 24 * i:60 + 24 * i])[0]) for i in range(n_lib)]
    base = 56 + 24 * n_lib
    imports = [cstr(struct.unpack('>I', loader[base + 4 * i:base + 4 * i + 4])[0] & 0xFFFFFF)
               for i in range(n_imp)]
    imp_at = relocated_imports(loader, header, imports)

    # Exported functions: transition vectors in the data section.
    labels, toc = {}, None
    keys = hash_off + 4 * (1 << hash_pow)
    syms = keys + 4 * n_exp
    for i in range(n_exp):
        length = struct.unpack('>I', loader[keys + 4 * i:keys + 4 * i + 4])[0] >> 16
        cn, value, sec = struct.unpack('>IIh', loader[syms + 10 * i:syms + 10 * i + 10])
        o = strings + (cn & 0xFFFFFF)
        if cn >> 24 == 2 and sec == 1 and value + 8 <= len(data):
            entry, toc = struct.unpack('>II', data[value:value + 8])
            labels[entry] = loader[o:o + length].decode('mac_roman')

    md = Cs(CS_ARCH_PPC, CS_MODE_32 | CS_MODE_BIG_ENDIAN)
    md.skipdata = True
    ins = list(md.disasm(code, 0))
    glue = re.compile(r'r12, (-?(?:0x)?[0-9a-f]+)\(r2\)')
    if len(sys.argv) > 4:
        toc = int(sys.argv[4], 16)
    elif toc is None:
        # No exports: the base under which most import glue loads resolve.
        offs = [int(m.group(1), 0) for m in
                (glue.match(i.op_str) for i in ins if i.mnemonic == 'lwz') if m]
        toc = max(range(0, 0x800, 4), key=lambda t: sum(o + t in imp_at for o in offs)) if offs else 0
        if main_sec == 1 and not offs:
            toc = struct.unpack('>I', data[main_off + 4:main_off + 8])[0]

    stubs = {}
    for i in ins:
        m = glue.match(i.op_str)
        if i.mnemonic == 'lwz' and m and int(m.group(1), 0) + toc in imp_at:
            stubs[i.address] = imp_at[int(m.group(1), 0) + toc]

    with open(out + '.asm', 'w') as f:
        f.write('; libraries: %s\n; TOC base %#x, %d imports, %d exports\n'
                % (', '.join(libs), toc, len(imp_at), n_exp))
        for i in ins:
            note, ops = '', i.op_str
            if i.address in labels:
                f.write('\n%s:\n' % labels[i.address])
            m = re.search(r'(-?(?:0x)?[0-9a-f]+)\(r2\)', ops)
            if m and i.mnemonic == 'lwz':
                t = int(m.group(1), 0) + toc
                if t in imp_at:
                    note = ' ; IMPORT ' + imp_at[t]
                elif 0 <= t < len(data) - 4:
                    note = ' ; toc[%x]=%08x' % (t, struct.unpack('>I', data[t:t + 4])[0])
            m = re.search(r'r\d+, r2, (-?(?:0x)?[0-9a-f]+)$', ops)
            if m and i.mnemonic == 'addi':
                t = int(m.group(1), 0) + toc
                if 0 <= t < len(data):
                    s = data[t:min(data.find(b'\0', t), t + 60)]
                    if len(s) > 1 and all(32 <= c < 127 for c in s):
                        note = ' ; "%s"' % s.decode()
                    else:
                        note = ' ; data[%x]=%s' % (t, data[t:t + 12].hex())
            m = re.match(r'0x([0-9a-f]+)$', ops)
            if i.mnemonic == 'bl' and m:
                t = int(m.group(1), 16)
                if t in stubs:
                    note = ' ; CALL ' + stubs[t]
                elif t in labels:
                    note = ' ; -> ' + labels[t]
            f.write('%06x: %-8s %s%s\n' % (i.address, i.mnemonic, ops, note))
    open(out + '.code', 'wb').write(code)
    open(out + '.data', 'wb').write(data)
    name = re.split(r'[\\/]', out)[-1]
    print('%s %s %x' % (name, code[:64].hex(), len(code)))


if __name__ == '__main__':
    main()
