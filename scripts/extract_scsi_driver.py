"""Tiny read-only HFS reader (analysis helper): list files, extract forks, parse resource forks."""
import struct, sys

def u16(b,o): return struct.unpack('>H',b[o:o+2])[0]
def u32(b,o): return struct.unpack('>I',b[o:o+4])[0]

class HFS:
    def __init__(s, img):
        s.img = img
        m = img[1024:1024+162]
        assert u16(m,0) == 0x4244, 'not HFS'
        s.alblk = u32(m,20); s.alst = u16(m,28)
        s.ct_size = u32(m,146)
        s.ct_ext = [(u16(m,150+4*i),u16(m,152+4*i)) for i in range(3)]
        s.catalog = s.read_extents(s.ct_ext, s.ct_size)
    def read_extents(s, exts, length):
        out = b''
        for st,cnt in exts:
            if cnt == 0: continue
            o = s.alst*512 + st*s.alblk
            out += s.img[o:o+cnt*s.alblk]
        return out[:length]
    def files(s):
        cat = s.catalog; ns = 512
        res = []
        for n in range(len(cat)//ns):
            node = cat[n*ns:(n+1)*ns]
            if node[8] != 0xFF: continue
            nrec = u16(node,10)
            for r in range(nrec):
                off = u16(node, ns-2*(r+1))
                klen = node[off]
                if klen == 0: continue
                parent = u32(node, off+2); nlen = node[off+6]
                name = node[off+7:off+7+nlen].decode('mac_roman','replace')
                rec = off + 1 + klen
                if rec & 1: rec += 1
                if node[rec] == 2:
                    ft = node[rec+4:rec+8]; cr = node[rec+8:rec+12]
                    dl = u32(node,rec+26); rl = u32(node,rec+36)
                    dext = [(u16(node,rec+74+4*i),u16(node,rec+76+4*i)) for i in range(3)]
                    rext = [(u16(node,rec+86+4*i),u16(node,rec+88+4*i)) for i in range(3)]
                    res.append(dict(name=name,parent=parent,type=ft,creator=cr,dlen=dl,rlen=rl,dext=dext,rext=rext))
        return res
    def data_fork(s, f): return s.read_extents(f['dext'], f['dlen'])
    def rsrc_fork(s, f): return s.read_extents(f['rext'], f['rlen'])

def resources(rf):
    dofs, mofs, dlen, mlen = struct.unpack('>IIII', rf[:16])
    m = rf[mofs:mofs+mlen]
    tl = u16(m,24); nl = u16(m,26)
    ntypes = u16(m,tl) + 1
    out = []
    for i in range(ntypes):
        t = m[tl+2+8*i: tl+6+8*i]; cnt = u16(m,tl+6+8*i)+1; ro = u16(m,tl+8+8*i)
        for j in range(cnt):
            e = tl + ro + 12*j
            rid = struct.unpack('>h',m[e:e+2])[0]; no = u16(m,e+2)
            do = u32(m,e+4) & 0xFFFFFF
            ln = u32(rf, dofs+do)
            name = ''
            if no != 0xFFFF:
                l = m[nl+no]; name = m[nl+no+1:nl+no+1+l].decode('mac_roman','replace')
            out.append((t.decode('mac_roman'), rid, name, rf[dofs+do+4:dofs+do+4+ln]))
    return out

if __name__ == '__main__':
    import argparse
    ap = argparse.ArgumentParser(description="Extract Apple's SCSI driver ('scsi' 128) from Apple HD SC Setup on a System 7 Disk Tools image (raw or Disk Copy 4.2).")
    ap.add_argument('disk'); ap.add_argument('out')
    a = ap.parse_args()
    raw = open(a.disk, 'rb').read()
    if len(raw) == 1474644: raw = raw[84:84 + 1474560]
    h = HFS(raw)
    f = next(x for x in h.files() if x['name'] == 'Apple HD SC Setup')
    drv = next(d for t, i, n, d in resources(h.rsrc_fork(f)) if t == 'scsi' and i == 128)
    open(a.out, 'wb').write(drv)
    print('wrote %d bytes to %s' % (len(drv), a.out))
