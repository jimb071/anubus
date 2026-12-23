#!/usr/bin/env python3
"""List or extract resources of a file on an HFS volume image.

    python scripts/hfsres.py VOLUME.hfv                      files with 'thng' resources
    python scripts/hfsres.py VOLUME.hfv "System"             that file's resources
    python scripts/hfsres.py VOLUME.hfv "System" nift -20489 OUT.bin

VOLUME is a bare HFS volume (the master directory block at 0x400). File
names are matched exactly; with several files of one name the first in the
catalog wins. Used to pull the Mac OS sound components and libraries
('thng', 'nift', 'nlib') out of a System file for scripts/pefdis.py.
"""
import mmap
import struct
import sys


class Volume:
    def __init__(self, path):
        f = open(path, 'rb')
        self.mm = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        mdb = self.mm[0x400:0x400 + 162]
        if mdb[:2] != b'BD':
            raise SystemExit('not an HFS volume (no master directory block at 0x400)')
        self.block = struct.unpack('>I', mdb[0x14:0x18])[0]
        self.first = struct.unpack('>H', mdb[0x1C:0x1E])[0]
        xt_size = struct.unpack('>I', mdb[0x82:0x86])[0]
        xt = struct.unpack('>6H', mdb[0x86:0x92])
        ct_size = struct.unpack('>I', mdb[0x92:0x96])[0]
        ct = struct.unpack('>6H', mdb[0x96:0xA2])
        # The extents overflow file: (fork, file number) -> further extents.
        self.overflow = {}
        for rec in self.leaves(self.read(xt, xt_size)):
            if rec[0] != 7:
                continue
            fork, num, start = struct.unpack('>BIH', rec[1:8])
            self.overflow.setdefault((fork, num), []).append(
                (start, struct.unpack('>6H', rec[8:20])))
        self.files = []
        for rec in self.leaves(self.read(ct, ct_size)):
            key_len = rec[0]
            parent = struct.unpack('>I', rec[2:6])[0]
            name = rec[7:7 + rec[6]].decode('mac_roman')
            o = 1 + key_len
            o += o & 1
            d = rec[o:]
            if d[0] != 2:
                continue
            self.files.append(dict(
                name=name, parent=parent,
                num=struct.unpack('>I', d[0x14:0x18])[0],
                type=d[4:8], creator=d[8:12],
                data_len=struct.unpack('>I', d[0x1A:0x1E])[0],
                rsrc_len=struct.unpack('>I', d[0x24:0x28])[0],
                data_ext=struct.unpack('>6H', d[0x4A:0x56]),
                rsrc_ext=struct.unpack('>6H', d[0x56:0x62])))

    def read(self, ext, size, fork=None, num=None):
        runs = [(ext[i], ext[i + 1]) for i in (0, 2, 4) if ext[i + 1]]
        for _, more in sorted(self.overflow.get((fork, num), [])):
            runs += [(more[i], more[i + 1]) for i in (0, 2, 4) if more[i + 1]]
        at = lambda b: self.first * 512 + b * self.block
        return b''.join(self.mm[at(s):at(s) + n * self.block] for s, n in runs)[:size]

    @staticmethod
    def leaves(tree):
        for n in range(len(tree) // 512):
            node = tree[n * 512:(n + 1) * 512]
            if node[8] != 0xFF:
                continue
            for i in range(struct.unpack('>H', node[10:12])[0]):
                a = struct.unpack('>H', node[510 - 2 * i:512 - 2 * i])[0]
                b = struct.unpack('>H', node[508 - 2 * i:510 - 2 * i])[0]
                yield node[a:b]

    def resource_fork(self, f):
        return self.read(f['rsrc_ext'], f['rsrc_len'], 0xFF, f['num'])


def resources(fork):
    """{(type, id): (offset of the data in the fork, length, name)}"""
    if len(fork) < 16:
        return {}
    data_off, map_off, _, map_len = struct.unpack('>4I', fork[:16])
    if map_off + map_len > len(fork) or map_len < 28:
        return {}
    m = fork[map_off:map_off + map_len]
    types = struct.unpack('>H', m[24:26])[0]
    names = struct.unpack('>H', m[26:28])[0]
    out = {}
    for i in range((struct.unpack('>H', m[types:types + 2])[0] + 1) & 0xFFFF):
        t = m[types + 2 + 8 * i:types + 10 + 8 * i]
        if len(t) < 8:
            break
        count = struct.unpack('>H', t[4:6])[0] + 1
        refs = types + struct.unpack('>H', t[6:8])[0]
        for j in range(count):
            r = m[refs + 12 * j:refs + 12 * j + 12]
            if len(r) < 12:
                break
            rid, name_off = struct.unpack('>hH', r[:4])
            off = data_off + (struct.unpack('>I', r[4:8])[0] & 0xFFFFFF)
            name = ''
            if name_off != 0xFFFF:
                p = names + name_off
                name = m[p + 1:p + 1 + m[p]].decode('mac_roman')
            out[(t[:4], rid)] = (off + 4, struct.unpack('>I', fork[off:off + 4])[0], name)
    return out


def main():
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    vol = Volume(sys.argv[1])
    if len(sys.argv) == 2:
        for f in vol.files:
            if f['rsrc_len'] < 100:
                continue
            fork = vol.resource_fork(f)
            things = [(k[1], fork[o:o + 12]) for k, (o, _, _) in resources(fork).items()
                      if k[0] == b'thng']
            if things:
                print(f['name'], f['type'], f['creator'], sorted(things))
        return
    match = [f for f in vol.files if f['name'] == sys.argv[2]]
    if not match:
        raise SystemExit('no file named %r' % sys.argv[2])
    fork = vol.resource_fork(match[0])
    res = resources(fork)
    if len(sys.argv) >= 6:
        key = (sys.argv[3].encode('mac_roman').ljust(4), int(sys.argv[4], 0))
        off, length, _ = res[key]
        open(sys.argv[5], 'wb').write(fork[off:off + length])
        print('%d bytes' % length)
        return
    for (kind, rid), (off, length, name) in sorted(res.items()):
        print('%s %6d  %7d bytes  %s' % (kind.decode('mac_roman'), rid, length, name))


if __name__ == '__main__':
    main()
