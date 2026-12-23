/*
 * AnubusGfxService: owns the Anubus Virtual Display's command ring for
 * user space. It matches the card's IOPCIDevice in a match category of its
 * own, so the display driver (IONDRVFramebuffer, running the card's NDRV)
 * still drives the screen beside it.
 */
#ifndef ANUBUS_GFX_SERVICE_H
#define ANUBUS_GFX_SERVICE_H

#include <IOKit/IOService.h>
#include <IOKit/IOBufferMemoryDescriptor.h>
#include <IOKit/pci/IOPCIDevice.h>

class AnubusGfxService : public IOService
{
    OSDeclareDefaultStructors(AnubusGfxService)

private:
    IOPCIDevice *fPCI;
    IOMemoryMap *fRegisters;
    IOBufferMemoryDescriptor *fShared;
    IOPhysicalAddress fSharedPhysical;
    UInt32 fVersion;
    bool fOpen;

public:
    virtual bool start(IOService *provider);
    virtual void stop(IOService *provider);

    UInt32 readRegister(UInt32 offset);
    void writeRegister(UInt32 offset, UInt32 value);

    /* Point the card's ring at the shared buffer and empty it. */
    void resetRing();

    /* One user client at a time owns the ring. */
    bool claimRing();
    void releaseRing();

    IOMemoryDescriptor *registerMemory();
    IOMemoryDescriptor *sharedMemory() { return fShared; }
    IOPhysicalAddress sharedPhysical() { return fSharedPhysical; }
    UInt32 version() { return fVersion; }
};

#endif
