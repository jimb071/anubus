"""Disassemble a PowerPC ROM mapped at the top of 4 GB: disppc.py ROM ADDR [BYTES] (ADDR like ff8402a4)."""
import sys
from capstone import Cs, CS_ARCH_PPC, CS_MODE_BIG_ENDIAN, CS_MODE_32
rom = open(sys.argv[1], 'rb').read()
base = 0x100000000 - len(rom)
addr = int(sys.argv[2], 16)
n = int(sys.argv[3], 16) if len(sys.argv) > 3 else 0x40
md = Cs(CS_ARCH_PPC, CS_MODE_BIG_ENDIAN | CS_MODE_32)
for a in range(addr, addr + n, 4):
    w = rom[a - base:a - base + 4]
    got = list(md.disasm(w, a, 1))
    if got:
        i = got[0]
        print(f"{a:08X}  {w.hex()}  {i.mnemonic} {i.op_str}")
    else:
        print(f"{a:08X}  {w.hex()}  .long")
