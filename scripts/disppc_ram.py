"""Disassemble PowerPC code from a RAM dump: disppc_ram.py RAM.bin PHYS_ADDR [BYTES]."""
import sys
from capstone import Cs, CS_ARCH_PPC, CS_MODE_BIG_ENDIAN, CS_MODE_32
ram = open(sys.argv[1], 'rb').read()
addr = int(sys.argv[2], 16)
n = int(sys.argv[3], 16) if len(sys.argv) > 3 else 0x40
md = Cs(CS_ARCH_PPC, CS_MODE_BIG_ENDIAN | CS_MODE_32)
for a in range(addr, addr + n, 4):
    w = ram[a:a + 4]
    got = list(md.disasm(w, a, 1))
    print(f"{a:08X}  {w.hex()}  " + (f"{got[0].mnemonic} {got[0].op_str}" if got else ".long"))
