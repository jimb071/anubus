/*
 * AnubusGfxUserClient.cpp: see AnubusGfxUserClient.h. Written for Mac OS
 * X 10.2 (Jaguar); not built or run yet (see ../README.md).
 */
#include "AnubusGfxUserClient.h"
#include "AnubusGfxShared.h"
#include <IOKit/IOLib.h>

#define super IOUserClient
OSDefineMetaClassAndStructors(AnubusGfxUserClient, IOUserClient)

bool AnubusGfxUserClient::initWithTask(task_t owningTask, void *securityID,
                                       UInt32 type)
{
    if (!super::initWithTask(owningTask, securityID, type))
        return false;
    fTask = owningTask;
    fOwner = 0;
    fClaimed = false;
    return true;
}

bool AnubusGfxUserClient::start(IOService *provider)
{
    fOwner = OSDynamicCast(AnubusGfxService, provider);
    if (!fOwner || !super::start(provider))
        return false;
    /* One task owns the ring at a time: a second open fails. */
    if (!fOwner->claimRing())
        return false;
    fClaimed = true;
    fOwner->resetRing();

    fMethods[kAnubusMethodGetInfo].object = this;
    fMethods[kAnubusMethodGetInfo].func =
        (IOMethod)&AnubusGfxUserClient::getInfo;
    fMethods[kAnubusMethodGetInfo].count0 = 0;
    fMethods[kAnubusMethodGetInfo].count1 = 3;
    fMethods[kAnubusMethodGetInfo].flags = kIOUCScalarIScalarO;

    fMethods[kAnubusMethodResetRing].object = this;
    fMethods[kAnubusMethodResetRing].func =
        (IOMethod)&AnubusGfxUserClient::resetRing;
    fMethods[kAnubusMethodResetRing].count0 = 0;
    fMethods[kAnubusMethodResetRing].count1 = 0;
    fMethods[kAnubusMethodResetRing].flags = kIOUCScalarIScalarO;
    return true;
}

IOReturn AnubusGfxUserClient::clientClose()
{
    if (fClaimed && fOwner) {
        /* Whatever the task left in the ring is dropped. */
        fOwner->resetRing();
        fOwner->releaseRing();
        fClaimed = false;
    }
    if (!isInactive())
        terminate();
    return kIOReturnSuccess;
}

IOReturn AnubusGfxUserClient::clientDied()
{
    return clientClose();
}

IOExternalMethod *AnubusGfxUserClient::getTargetAndMethodForIndex(
    IOService **target, UInt32 index)
{
    if (index >= kAnubusMethodCount)
        return 0;
    *target = this;
    return &fMethods[index];
}

IOReturn AnubusGfxUserClient::clientMemoryForType(UInt32 type,
                                                  IOOptionBits *options,
                                                  IOMemoryDescriptor **memory)
{
    IOMemoryDescriptor *md = 0;
    switch (type) {
    case kAnubusMemoryRegisters:
        md = fOwner->registerMemory();
        /* Device memory: the map is cache-inhibited and guarded. */
        *options = kIOMapInhibitCache;
        break;
    case kAnubusMemoryShared:
        md = fOwner->sharedMemory();
        *options = 0;
        break;
    default:
        return kIOReturnBadArgument;
    }
    if (!md)
        return kIOReturnNoMemory;
    /* The caller releases the reference it is given. */
    md->retain();
    *memory = md;
    return kIOReturnSuccess;
}

IOReturn AnubusGfxUserClient::getInfo(UInt32 *physical, UInt32 *size,
                                      UInt32 *version, void *, void *, void *)
{
    *physical = (UInt32)fOwner->sharedPhysical();
    *size = kAnubusSharedBytes;
    *version = fOwner->version();
    return kIOReturnSuccess;
}

IOReturn AnubusGfxUserClient::resetRing(void *, void *, void *, void *,
                                        void *, void *)
{
    fOwner->resetRing();
    return kIOReturnSuccess;
}
