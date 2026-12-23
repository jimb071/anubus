"""Hand assembler for the Anubus NuBus display's video driver (68000 code;
the "VCV" of the file's name is what the card was first called). Prints a
Rust byte array.

    python scripts/asm_vcv_driver.py          # the DRIVER array for vcv_driver.rs
    python scripts/asm_vcv_driver.py --list   # a disassembly (needs capstone)

Conventions: A0 = I/O parameter block, A1 = DCE (dCtlDevBase at +42), the
routines are entered by the Device Manager and finish through JIODone ($8FC).
Control and Status save D3-D7/A2-A6, switch the MMU to 32-bit mode (_SwapMMUMode,
$A05D: the DCE holds a 32-bit base and the OS may be in 24-bit mode) while they
touch the card, and switch back before they leave. The registers are found from
the slot number (dCtlSlot) at $FsS00000 + REGS; csBaseAddr is the frame
buffer's address as the card's FRAME_BASE registers give it (the start of the
super slot space, $s0000000, or a place in the standard space).

The calls the code here does not answer itself go to the card's model through
a mailbox in its registers (label "mbox"): the first 32 bytes of the csParam
record are copied to MBOX, the csCode (with bit 7 for Status) is written to
CALL, which runs the call in the emulator (`VideoCard::driver_call`); then
OUT_LEN bytes come back to the record, AUX_LEN bytes go to the address in
AUX_PTR (a VPBlock the record points at), and RESULT is the result code.
"""
import struct, sys

REGS = 0x000F0000  # register block offset from the slot base

def w(x): return struct.pack(">H", x & 0xFFFF)
def l(x): return struct.pack(">I", x & 0xFFFFFFFF)

class Asm:
    def __init__(self): self.items=[]; self.labels={}; self.pos=0
    def raw(self,*chunks):
        b=b"".join(chunks); self.items.append(("raw",b)); self.pos+=len(b)
    def label(self,n): self.labels[n]=self.pos
    def br(self,cc,n):   # 16-bit displacement branch / bsr
        self.items.append(("br",cc,n,self.pos)); self.pos+=4
    def dbra(self,reg,n):
        self.items.append(("dbra",reg,n,self.pos)); self.pos+=4
    def lea_pc(self,areg,n):
        self.items.append(("leapc",areg,n,self.pos)); self.pos+=4
    def assemble(self):
        out=b""
        for it in self.items:
            if it[0]=="raw": out+=it[1]
            elif it[0]=="br":
                _,cc,n,at=it; d=self.labels[n]-(at+2)
                out+=bytes([cc,0])+w(d)
            elif it[0]=="dbra":
                _,reg,n,at=it; d=self.labels[n]-(at+2)
                out+=w(0x51C8|reg)+w(d)
            elif it[0]=="leapc":
                _,areg,n,at=it; d=self.labels[n]-(at+2)
                out+=w(0x41FA|(areg<<9))+w(d)
        return out

BRA,BSR,BEQ,BHI,BMI,BLT,BNE,BGE=0x60,0x61,0x67,0x62,0x6B,0x6D,0x66,0x6C
SWAP_MMU=0xA05D
NBIG=29  # IDs $98..$B5: resolutions 4..8, six depths each
a=Asm()
# ---- Open / Close / Prime: nothing to save, they return with D0 = result
# Open installs the card's slot interrupt handler (a 16-byte slot queue element
# from the system heap, kept in dCtlStorage) and switches the card's vertical
# blanking interrupt on. Without it nothing runs the slot's VBL tasks, and the
# cursor of a screen on this card never moves.
a.label("open")
a.raw(w(0x48E7),w(0x00C0))                                     # movem.l a0-a1,-(a7)
a.raw(w(0x7010),w(0xA71E))                                     # moveq #16,d0 ; _NewPtr ,SYS,CLEAR
a.raw(w(0x226F),w(4))                                          # movea.l 4(a7),a1   DCE
a.raw(w(0x2008))                                               # move.l a0,d0
a.br(BEQ,"openfail")
a.raw(w(0x2348),w(20))                                         # move.l a0,20(a1)   dCtlStorage
a.raw(w(0x317C),w(6),w(4))                                     # move.w #6,4(a0)    sqType = sIQType
a.br(BSR,"regs")                                               # d0 = the card's register block
a.raw(w(0x2200))                                               # move.l d0,d1
a.raw(w(0x2141),w(12))                                         # move.l d1,12(a0)   sqParm = register block
a.raw(w(0x7000),w(0x1029),w(40))                               # moveq #0,d0 ; move.b 40(a1),d0   dCtlSlot
a.lea_pc(1,"handler")
a.raw(w(0x2149),w(8))                                          # move.l a1,8(a0)    sqAddr
a.raw(w(0xA075))                                               # _SIntInstall (a0 = element, d0 = slot)
a.raw(w(0x7001),w(SWAP_MMU))                                   # moveq #1,d0 ; _SwapMMUMode (-> 32-bit; d0 = old mode)
a.raw(w(0x2041))                                               # movea.l d1,a0
a.raw(w(0x226F),w(4))                                          # movea.l 4(a7),a1   DCE
a.raw(w(0x1169),w(41),w(0x18))                                 # move.b 41(a1),$18(a0)  dCtlSlotId -> ACTIVE: this sResource's screen
a.raw(w(0x117C),w(1),w(0x14))                                  # move.b #1,$14(a0)  interrupt enable
a.raw(w(SWAP_MMU))                                             # _SwapMMUMode (back)
a.raw(w(0x4CDF),w(0x0300))                                     # movem.l (a7)+,a0-a1
a.raw(w(0x7000),w(0x4E75))                                     # moveq #0,d0 ; rts
a.label("openfail")
a.raw(w(0x4CDF),w(0x0300))                                     # movem.l (a7)+,a0-a1
a.raw(w(0x70E9),w(0x4E75))                                     # moveq #-23,d0 ; rts (openErr)
# The register block of the card in the DCE's slot (a1 = DCE) -> d0, uses d1:
# $FsS00000 + REGS in the slot's standard space, whatever dCtlDevBase is (the
# frame buffer is in the super slot space, $s0000000).
a.label("regs")
a.raw(w(0x7000),w(0x1029),w(40))                               # moveq #0,d0 ; move.b 40(a1),d0   dCtlSlot
a.raw(w(0x2200),w(0xE989),w(0x8081))                           # move.l d0,d1 ; lsl.l #4,d1 ; or.l d1,d0   $ss
a.raw(w(0x4840),w(0xE988))                                     # swap d0 ; lsl.l #4,d0   $0sS00000
a.raw(w(0x0080),l(0xF0000000|REGS))                            # ori.l #$F0000000+REGS,d0
a.raw(w(0x4E75))                                               # rts
# The slot interrupt handler: A1 = sqParm (the register block, a 32-bit
# address: the MMU is switched to 32-bit mode around the register access, as in
# Control and Status). Reading the VBL register drops the interrupt; then the
# slot's VBL tasks run (JVBLTask, $D28, D0 = slot). Returns D0 = 1: the
# interrupt was this card's. Only D0 and A1 are changed.
a.label("handler")
a.raw(w(0x2F09))                                               # move.l a1,-(a7)
a.raw(w(0x7001),w(SWAP_MMU))                                   # moveq #1,d0 ; _SwapMMUMode
a.raw(w(0x2257))                                               # movea.l (a7),a1
a.raw(w(0x4A29),w(0x10))                                       # tst.b $10(a1)      clears the interrupt
a.raw(w(SWAP_MMU))                                             # _SwapMMUMode (back; d0 = old mode)
a.raw(w(0x201F))                                               # move.l (a7)+,d0
a.raw(w(0xE198))                                               # rol.l #8,d0
a.raw(w(0x0280),l(0xF))                                        # andi.l #$F,d0      slot number
a.raw(w(0x2278),w(0x0D28),w(0x4E91))                           # movea.l $D28.w,a1 ; jsr (a1)
a.raw(w(0x7001),w(0x4E75))                                     # moveq #1,d0 ; rts
a.label("close");  a.raw(w(0x70E8),w(0x4E75))                  # moveq #-24,d0 ; rts (closeErr)
a.label("prime");  a.raw(w(0x70EF))                            # moveq #-17,d0 ; falls into done_raw
a.label("done_raw"); a.raw(w(0x2F38),w(0x08FC),w(0x4E75))      # move.l $8FC.w,-(a7) ; rts   (JIODone)
# ---- leave Control/Status: back to the caller's addressing mode, restore, finish
a.label("done")
a.raw(w(0x2E00),w(0x200E),w(SWAP_MMU),w(0x2007))               # move.l d0,d7 ; move.l a6,d0 ; _SwapMMUMode ; move.l d7,d0
a.raw(w(0x4CDF),w(0x7CF8))                                     # movem.l (a7)+,d3-d7/a2-a6
a.raw(w(0x2F38),w(0x08FC),w(0x4E75))                           # move.l $8FC.w,-(a7) ; rts
# ---- csBaseAddr -> D0: the frame buffer's address as the card gives it in
# the caller's addressing mode (a6 = old mode, 0 = 24-bit): FRAME_BASE ($A0)
# for a 32-bit caller, FRAME_BASE_24 ($A4) for a 24-bit one. The card in the
# super slot space answers $s0000000 to both; a card whose frame is in the
# standard space (for the Slot Manager of the IIx-family ROM, which does not
# reach the super slot space) answers $Fs00xxxx and $s0xxxx. a4 = registers
a.label("base")
a.raw(w(0x200E),w(0x4A00))                                     # move.l a6,d0 ; tst.b d0
a.br(BNE,"base32")
a.raw(w(0x202C),w(0xA4),w(0x4E75))                             # move.l $A4(a4),d0 ; rts
a.label("base32")
a.raw(w(0x202C),w(0xA0),w(0x4E75))                             # move.l $A0(a4),d0 ; rts
# ---- strip the flag byte of a 24-bit caller pointer (a6 = old mode; 0 = 24-bit)
for reg,areg_enc,name in ((2,2,"strip_a2"),(5,5,"strip_a5")):
    a.label(name)
    a.raw(w(0x200E),w(0x4A00))                                 # move.l a6,d0 ; tst.b d0
    a.br(BNE,name+"_ret")
    a.raw(w(0x2008|reg),w(0x0280),l(0x00FFFFFF))               # move.l aN,d0 ; andi.l #$FFFFFF,d0
    a.raw(w(0x2040|(reg<<9)))                                  # movea.l d0,aN
    a.label(name+"_ret"); a.raw(w(0x4E75))                     # rts
# ---- prologue shared by Control and Status
def prologue():
    a.raw(w(0x48E7),w(0x1F3E))                                 # movem.l d3-d7/a2-a6,-(a7)
    a.raw(w(0x2468),w(28))                                     # movea.l 28(a0),a2   csParam
    a.raw(w(0x3628),w(26))                                     # move.w  26(a0),d3   csCode
    a.raw(w(0x2669),w(42))                                     # movea.l 42(a1),a3   dCtlDevBase (frame buffer)
    a.br(BSR,"regs")
    a.raw(w(0x2840))                                           # movea.l d0,a4   registers
    a.raw(w(0x7001),w(SWAP_MMU))                               # moveq #1,d0 ; _SwapMMUMode (-> 32-bit)
    a.raw(w(0x2C40))                                           # movea.l d0,a6   old mode
    a.br(BSR,"strip_a2")                                       # a 24-bit caller's pointers carry flags
# ---- Control
a.label("ctl"); prologue()
a.raw(w(0x0C43),w(2));  a.br(BEQ,"setmode")
a.raw(w(0x0C43),w(3));  a.br(BEQ,"setent")
a.raw(w(0x0C43),w(0));  a.br(BEQ,"setmode0")
a.raw(w(0x0C43),w(9));  a.br(BEQ,"setdef")
for code in (1,4,5,6,8):
    a.raw(w(0x0C43),w(code)); a.br(BEQ,"ok")
a.raw(w(0x7800)); a.br(BRA,"mbox")                             # moveq #0,d4 ; the model answers the rest
# SetDefaultMode: csParam -> the spID of the video sResource (monitor setting)
# to start with from now on; the card keeps it.
a.label("setdef")
a.raw(w(0x1952),w(0x1C))                                       # move.b (a2),$1C(a4)   DEFAULT
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("ok");  a.raw(w(0x7000)); a.br(BRA,"done")
a.label("setmode0")                                            # Reset: 640x480, 8 bits
a.raw(w(0x7403),w(0x7C01)); a.br(BRA,"apply")                  # moveq #3,d2 ; moveq #1,d6
a.label("setmode")
a.raw(w(0x3412))                                               # move.w (a2),d2
a.raw(w(0x0442),w(0x80))                                       # subi.w #$80,d2
a.raw(w(0x0C42),w(23)); a.br(BHI,"bigid")                      # cmpi.w #23,d2 ; bhi bigid
a.raw(w(0x0642),w(6))                                          # addi.w #6,d2   ID 0 is 640x480x1: rotate to resolution*6+depth
a.raw(w(0x0C42),w(24)); a.br(BLT,"rot")                        # cmpi.w #24,d2 ; blt rot
a.raw(w(0x0442),w(24))                                         # subi.w #24,d2
a.label("rot")
a.raw(w(0x7C00))                                               # moveq #0,d6   resolution index
a.label("div6")
a.raw(w(0x0C42),w(6)); a.br(BLT,"apply")                       # cmpi.w #6,d2 ; blt apply
a.raw(w(0x5D42),w(0x5246)); a.br(BRA,"div6")                   # subq.w #6,d2 ; addq.w #1,d6
a.label("bigid")                                               # IDs $98 and up: resolution 4.., ID = $80 + resolution*6 + depth
a.raw(w(0x0442),w(24))                                         # subi.w #24,d2   (offset into the large modes)
a.raw(w(0x0C42),w(NBIG)); a.br(BHI,"bad")                      # cmpi.w #NBIG,d2 ; bhi bad
a.raw(w(0x7C04)); a.br(BRA,"div6")                             # moveq #4,d6 ; bra div6
a.label("apply")                                               # d2 = depth index, d6 = resolution
a.lea_pc(5,"table")
a.raw(w(0x197C),w(1),w(8))                                     # move.b #1,8(a4)   depth 1 always fits
a.raw(w(0x1946),w(0x0C))                                       # move.b d6,$C(a4)  resolution
a.raw(w(0x1975),w(0x2000),w(8))                                # move.b (a5,d2.w),8(a4)  depth
a.br(BSR,"base")
a.raw(w(0x2540),w(8))                                          # move.l d0,8(a2)  csBaseAddr
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("bad"); a.raw(w(0x70EF)); a.br(BRA,"done")
# SetEntries: csTable ptr, csStart, csCount(-1)
a.label("setent")
a.raw(w(0x2A52))                                               # movea.l (a2),a5
a.br(BSR,"strip_a5")
a.raw(w(0x382A),w(4))                                          # move.w 4(a2),d4
a.raw(w(0x3A2A),w(6))                                          # move.w 6(a2),d5
a.raw(w(0x7C00))                                               # moveq #0,d6
a.label("loop")
a.raw(w(0x3E06),w(0x4A44)); a.br(BMI,"useval")                 # move.w d6,d7 ; tst.w d4 ; bmi
a.raw(w(0xDE44)); a.br(BRA,"have")                             # add.w d4,d7
a.label("useval"); a.raw(w(0x3E15))                            # move.w (a5),d7
a.label("have")
a.raw(w(0x1887))                                               # move.b d7,(a4)   CLUT index
a.raw(w(0x196D),w(2),w(4))                                     # move.b 2(a5),4(a4)  red
a.raw(w(0x196D),w(4),w(4))                                     # green
a.raw(w(0x196D),w(6),w(4))                                     # blue
a.raw(w(0x508D),w(0x5246))                                     # addq.l #8,a5 ; addq.w #1,d6
a.dbra(5,"loop")
a.raw(w(0x7000)); a.br(BRA,"done")
# ---- Status
a.label("status"); prologue()
a.raw(w(0x0C43),w(2)); a.br(BEQ,"getmode")
a.raw(w(0x0C43),w(3)); a.br(BEQ,"getent")
a.raw(w(0x0C43),w(5)); a.br(BEQ,"getmode")
a.raw(w(0x0C43),w(9)); a.br(BEQ,"getdef")
a.raw(w(0x0C43),w(8)); a.br(BEQ,"getgamma")
a.raw(w(0x0C43),w(4)); a.br(BEQ,"getpages")
a.raw(w(0x7880))                                               # moveq #-128,d4 ; Status: the model answers the rest
# ---- a call the model answers: d3 = csCode, d4 = 0 (Control) or $80
# (Status), a2 = csParam, a4 = registers. Only d0, d4, d5, a3 and a5 are used
# (a0 and a1 stay the parameter block and the DCE for JIODone).
a.label("mbox")
a.raw(w(0x47EC),w(0x40))                                       # lea $40(a4),a3      MBOX
a.raw(w(0x2A4A))                                               # movea.l a2,a5
a.raw(w(0x7A1F))                                               # moveq #31,d5
a.label("mbin")
a.raw(w(0x16DD))                                               # move.b (a5)+,(a3)+
a.dbra(5,"mbin")
a.raw(w(0x8803))                                               # or.b d3,d4
a.raw(w(0x1944),w(0x60))                                       # move.b d4,$60(a4)   CALL: the model runs it
a.raw(w(0x7A00),w(0x1A2C),w(0x61))                             # moveq #0,d5 ; move.b $61(a4),d5   OUT_LEN
a.br(BEQ,"mbaux")
a.raw(w(0x5345))                                               # subq.w #1,d5
a.raw(w(0x47EC),w(0x40))                                       # lea $40(a4),a3
a.raw(w(0x2A4A))                                               # movea.l a2,a5
a.label("mbout")
a.raw(w(0x1ADB))                                               # move.b (a3)+,(a5)+
a.dbra(5,"mbout")
a.label("mbaux")
a.raw(w(0x7A00),w(0x1A2C),w(0x62))                             # moveq #0,d5 ; move.b $62(a4),d5   AUX_LEN
a.br(BEQ,"mbend")
a.raw(w(0x5345))                                               # subq.w #1,d5
a.raw(w(0x2A6C),w(0x68))                                       # movea.l $68(a4),a5  AUX_PTR
a.br(BSR,"strip_a5")
a.raw(w(0x47EC),w(0x70))                                       # lea $70(a4),a3      AUX
a.label("mbcopy")
a.raw(w(0x1ADB))                                               # move.b (a3)+,(a5)+
a.dbra(5,"mbcopy")
a.label("mbend")
# A SwitchMode to another monitor setting: SLOT_ID is that setting's spID, and
# the DCE takes it as its dCtlSlotId, because InitGDevice (which the Display
# Manager calls next) reads the new mode's video parameters from the
# sResource the DCE names.
a.raw(w(0x1A2C),w(0x63))                                       # move.b $63(a4),d5   SLOT_ID
a.br(BEQ,"mbres")
a.raw(w(0x2A49))                                               # movea.l a1,a5       the DCE: a 24-bit caller's pointer has a flag byte
a.br(BSR,"strip_a5")
a.raw(w(0x1B45),w(41))                                         # move.b d5,41(a5)    dCtlSlotId
a.label("mbres")
a.raw(w(0x302C),w(0x64),w(0x48C0))                             # move.w $64(a4),d0 ; ext.l d0   RESULT
a.br(BRA,"done")
a.label("getgamma")                                            # GetGamma: the linear table below
a.lea_pc(5,"gamma")
a.raw(w(0x248D))                                               # move.l a5,(a2)
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("getmode")
a.raw(w(0x7400))                                               # moveq #0,d2
a.raw(w(0x142C),w(8))                                          # move.b 8(a4),d2   depth bits
a.lea_pc(5,"table")
a.raw(w(0x7605))                                               # moveq #5,d3
a.label("find")
a.raw(w(0xB435),w(0x3000))                                     # cmp.b (a5,d3.w),d2
a.br(BEQ,"found")
a.dbra(3,"find")
a.raw(w(0x7603))                                               # not found: 8 bits
a.label("found")
a.raw(w(0x7C00),w(0x1C2C),w(0x0C))                             # moveq #0,d6 ; move.b $C(a4),d6  resolution
a.raw(w(0xCCFC),w(6))                                          # mulu.w #6,d6
a.raw(w(0xD646))                                               # add.w d6,d3   internal index
a.raw(w(0x0C43),w(24)); a.br(BGE,"bigok")                      # cmpi.w #24,d3 ; bge bigok   resolution 4 and up: no rotation
a.raw(w(0x0643),w(18))                                         # addi.w #18,d3
a.raw(w(0x0C43),w(24)); a.br(BLT,"idok")                       # cmpi.w #24,d3 ; blt idok
a.raw(w(0x0443),w(24))                                         # subi.w #24,d3
a.label("idok")
a.label("bigok")
a.raw(w(0x0643),w(0x80))                                       # addi.w #$80,d3
a.raw(w(0x3483))                                               # move.w d3,(a2)
a.raw(w(0x42AA),w(2))                                          # clr.l 2(a2)   csData
a.raw(w(0x426A),w(6))                                          # clr.w 6(a2)   csPage
a.br(BSR,"base")
a.raw(w(0x2540),w(8))                                          # move.l d0,8(a2) csBaseAddr
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("getent")                                              # GetEntries: the reverse of SetEntries
a.raw(w(0x2A52)); a.br(BSR,"strip_a5")                         # movea.l (a2),a5
a.raw(w(0x382A),w(4))                                          # move.w 4(a2),d4  csStart
a.raw(w(0x3A2A),w(6))                                          # move.w 6(a2),d5  csCount
a.raw(w(0x7C00))                                               # moveq #0,d6
a.label("gloop")
a.raw(w(0x3E06),w(0x4A44)); a.br(BMI,"guse")                   # move.w d6,d7 ; tst.w d4 ; bmi
a.raw(w(0xDE44)); a.br(BRA,"ghave")                            # add.w d4,d7
a.label("guse"); a.raw(w(0x3E15))                              # move.w (a5),d7
a.label("ghave")
a.raw(w(0x1887))                                               # move.b d7,(a4)    select the entry
for off in (2,4,6):
    a.raw(w(0x7000),w(0x102C),w(4))                            # moveq #0,d0 ; move.b 4(a4),d0   next colour byte
    a.raw(w(0x3200),w(0xE149),w(0x8041))                       # move.w d0,d1 ; lsl.w #8,d1 ; or.w d1,d0
    a.raw(w(0x3B40),w(off))                                    # move.w d0,off(a5)
a.raw(w(0x508D),w(0x5246))                                     # addq.l #8,a5 ; addq.w #1,d6
a.dbra(5,"gloop")
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("getdef")                                              # GetDefaultMode: the spID the card starts with
a.raw(w(0x14AC),w(0x1C))                                       # move.b $1C(a4),(a2)
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("getpages")
a.raw(w(0x357C),w(1),w(6))                                     # move.w #1,6(a2)
a.raw(w(0x7000)); a.br(BRA,"done")
a.label("table"); a.raw(bytes([1,2,4,8,16,24]))
# A GammaTbl that changes nothing: gVersion, gType, gFormulaSize, gChanCnt 1,
# gDataCnt 256, gDataWidth 8, then the identity.
a.label("gamma"); a.raw(w(0),w(0),w(0),w(1),w(256),w(8),bytes(range(256)))

code=a.assemble()
name=b".Display_Video_Anubus_GFX"
hdr_len=18+1+len(name)
pad=(-(hdr_len))%2
base=hdr_len+pad
def off(n): return base+a.labels[n]
header=w(0x4C00)+w(0)+w(0)+w(0)+w(off("open"))+w(off("prime"))+w(off("ctl"))+w(off("status"))+w(off("close"))+bytes([len(name)])+name+b"\0"*pad
drv=header+code
if "--list" in sys.argv:
    from capstone import *
    md=Cs(CS_ARCH_M68K,CS_MODE_BIG_ENDIAN|CS_MODE_M68K_040)
    off=0
    while off<len(code):
        got=False
        for i in md.disasm(code[off:off+12],off,1):
            print(f"{i.address:04X} {code[i.address:i.address+i.size].hex():<14} {i.mnemonic} {i.op_str}")
            off+=i.size; got=True; break
        if not got:
            print(f"{off:04X} {code[off:off+2].hex():<14} .word  ; _SwapMMUMode or data")
            off+=2
    print("labels",{k:hex(v) for k,v in a.labels.items()})
else:
    print("pub const DRIVER: &[u8] = &[")
    for i in range(0,len(drv),12):
        print("    "+", ".join(f"0x{b:02X}" for b in drv[i:i+12])+",")
    print("];")
    print(f"// {len(drv)} bytes; REGS={REGS:#x}")
