"""Disassemble a range of a 68k ROM: dis68k.py ROM START [COUNT_BYTES] (offsets hex, ROM mapped at $40800000)."""
import sys
from capstone import Cs, CS_ARCH_M68K, CS_MODE_BIG_ENDIAN, CS_MODE_M68K_040
rom = open(sys.argv[1], 'rb').read()
start = int(sys.argv[2], 16) & 0xFFFFF
n = int(sys.argv[3], 16) if len(sys.argv) > 3 else 0x80
md = Cs(CS_ARCH_M68K, CS_MODE_BIG_ENDIAN | CS_MODE_M68K_040)
off = start
end = start + n
while off < end:
    got = False
    for i in md.disasm(rom[off:off + 20], 0x40800000 + off, 1):
        raw = rom[off:off + i.size].hex()
        print(f"{i.address:08X}  {raw:<16} {i.mnemonic} {i.op_str}")
        off += i.size
        got = True
        break
    if not got:
        print(f"{0x40800000+off:08X}  {rom[off:off+2].hex():<16} .word")
        off += 2
