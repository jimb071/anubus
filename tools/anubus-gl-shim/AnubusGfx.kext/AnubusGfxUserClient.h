/*
 * AnubusGfxUserClient: what libanubus_gl.dylib opens (IOServiceOpen). It
 * maps the card's registers and the shared ring buffer into the task
 * (IOConnectMapMemory, kAnubusMemoryRegisters and kAnubusMemoryShared)
 * and answers two methods (AnubusGfxShared.h). Jaguar's IOUserClient
 * interface: getTargetAndMethodForIndex with an IOExternalMethod table.
 */
#ifndef ANUBUS_GFX_USER_CLIENT_H
#define ANUBUS_GFX_USER_CLIENT_H

#include <IOKit/IOUserClient.h>
#include "AnubusGfxService.h"

class AnubusGfxUserClient : public IOUserClient
{
    OSDeclareDefaultStructors(AnubusGfxUserClient)

private:
    task_t fTask;
    AnubusGfxService *fOwner;
    bool fClaimed;
    IOExternalMethod fMethods[2];

public:
    virtual bool initWithTask(task_t owningTask, void *securityID, UInt32 type);
    virtual bool start(IOService *provider);
    virtual IOReturn clientClose();
    virtual IOReturn clientDied();
    virtual IOExternalMethod *getTargetAndMethodForIndex(IOService **target,
                                                         UInt32 index);
    virtual IOReturn clientMemoryForType(UInt32 type, IOOptionBits *options,
                                         IOMemoryDescriptor **memory);

    IOReturn getInfo(UInt32 *physical, UInt32 *size, UInt32 *version,
                     void *, void *, void *);
    IOReturn resetRing(void *, void *, void *, void *, void *, void *);
};

#endif
