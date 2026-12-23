/*
 * AnubusGfxService.cpp: see AnubusGfxService.h. Written for Mac OS X 10.2
 * (Jaguar) and its gcc 3.1; not built or run yet (see ../README.md).
 */
#include "AnubusGfxService.h"
#include "AnubusGfxShared.h"
#include <IOKit/IOLib.h>
#include <libkern/OSByteOrder.h>

#define super IOService
OSDefineMetaClassAndStructors(AnubusGfxService, IOService)

bool AnubusGfxService::start(IOService *provider)
{
    if (!super::start(provider))
        return false;
    fPCI = OSDynamicCast(IOPCIDevice, provider);
    if (!fPCI)
        return false;
    fPCI->setMemoryEnable(true);
    fRegisters = fPCI->mapDeviceMemoryWithRegister(kIOPCIConfigBaseAddress1);
    if (!fRegisters) {
        IOLog("AnubusGfx: no register window (BAR 1)\n");
        return false;
    }
    if (readRegister(kAnubusRegID) != kAnubusGfxID) {
        IOLog("AnubusGfx: not the card: ID %08lx\n",
              (unsigned long)readRegister(kAnubusRegID));
        stop(provider);
        return false;
    }
    fVersion = readRegister(kAnubusRegVersion);
    if (fVersion < kAnubusGfxRingVersion ||
        !(readRegister(kAnubusRegCaps) & kAnubusGfxCapRing)) {
        IOLog("AnubusGfx: card version %lu has no command ring\n",
              (unsigned long)fVersion);
        stop(provider);
        return false;
    }
    /* The card reads the ring and the staging area at physical addresses,
     * so they are one contiguous, wired piece of memory. */
    fShared = IOBufferMemoryDescriptor::withOptions(
        kIODirectionInOut | kIOMemoryPhysicallyContiguous,
        kAnubusSharedBytes, page_size);
    if (!fShared) {
        IOLog("AnubusGfx: no memory for the ring\n");
        stop(provider);
        return false;
    }
    IOByteCount length = 0;
    fSharedPhysical = fShared->getPhysicalSegment(0, &length);
    if (!fSharedPhysical || length < kAnubusSharedBytes) {
        IOLog("AnubusGfx: the ring's memory is not contiguous\n");
        stop(provider);
        return false;
    }
    bzero(fShared->getBytesNoCopy(), kAnubusSharedBytes);
    resetRing();
    IOLog("AnubusGfx: card version %lu, ring at %08lx\n",
          (unsigned long)fVersion, (unsigned long)fSharedPhysical);
    registerService();
    return true;
}

void AnubusGfxService::stop(IOService *provider)
{
    if (fRegisters) {
        /* A size the card does not take turns its ring off. */
        writeRegister(kAnubusRegRingSize, 0);
        fRegisters->release();
        fRegisters = 0;
    }
    if (fShared) {
        fShared->release();
        fShared = 0;
    }
    super::stop(provider);
}

UInt32 AnubusGfxService::readRegister(UInt32 offset)
{
    volatile UInt32 *r = (volatile UInt32 *)fRegisters->getVirtualAddress();
    return OSReadLittleInt32((void *)r, offset);
}

void AnubusGfxService::writeRegister(UInt32 offset, UInt32 value)
{
    volatile UInt32 *r = (volatile UInt32 *)fRegisters->getVirtualAddress();
    OSWriteLittleInt32((void *)r, offset, value);
    OSSynchronizeIO();
}

void AnubusGfxService::resetRing()
{
    writeRegister(kAnubusRegRingBase, (UInt32)fSharedPhysical);
    writeRegister(kAnubusRegRingSize, kAnubusRingBytes);
    /* Empties the ring and clears an error. */
    writeRegister(kAnubusRegRingHead, 0);
}

bool AnubusGfxService::claimRing()
{
    bool ok = false;
    /* (Opens and closes come from the user clients, one at a time under
     * the IOService lock.) */
    lockForArbitration();
    if (!fOpen) {
        fOpen = true;
        ok = true;
    }
    unlockForArbitration();
    return ok;
}

void AnubusGfxService::releaseRing()
{
    lockForArbitration();
    fOpen = false;
    unlockForArbitration();
}

IOMemoryDescriptor *AnubusGfxService::registerMemory()
{
    return fPCI->getDeviceMemoryWithRegister(kIOPCIConfigBaseAddress1);
}
