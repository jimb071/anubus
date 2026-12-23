//! The PDM's on-board video: the frame buffer is in main memory (1 MB at
//! `0x100000`, or at 0 when the HMC's VBASE bit is set), scanned out by
//! AMIC through the Ariel II DAC. AMIC's video registers: the mode
//! (`+0x28000`: the monitor's timing in bits 0-4, blanking in bit 7), the
//! depth (`+0x28001`: 1, 2, 4, 8 or 16 bits) and the monitor sense
//! (`+0x28002`); Ariel's: the colour index (`+0x24000`), the colour
//! (`+0x24001`: red, green, blue, then the next index) and its
//! configuration (`+0x24002`). See docs/power-mac-pdm.md, "Video".

use mac_devices::sense::Monitor;

/// The HMC's bit that puts the frame buffer at 0 rather than 1 MB.
pub const HMC_VBASE: u32 = 33;

/// The timings the mode register selects: (mode, width, height).
pub const MODES: [(u8, u32, u32); 5] = [
    // Apple's 15" portrait display.
    (1, 640, 870),
    // The 12" RGB display.
    (2, 512, 384),
    // The 13" and 14" RGB displays.
    (6, 640, 480),
    // The 16" RGB display.
    (9, 832, 624),
    // VGA and SVGA displays.
    (0xB, 640, 480),
];

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Video {
    /// The mode register as written.
    pub mode: u8,
    /// The depth register as written (0-4: 1 to 16 bits).
    pub depth: u8,
    pub monitor: Monitor,
    /// The sense register: the drive bits as written, the lines read in
    /// bits 4-6.
    pub sense: u8,
    pub clut_index: u8,
    comp: u8,
    pending: [u8; 3],
    #[serde(with = "mac_devices::bytes::palette")]
    pub clut: [[u8; 3]; 256],
    pub ariel_config: u8,
}

impl Default for Video {
    fn default() -> Self {
        Video {
            mode: 0x9F,
            depth: 0,
            monitor: Monitor::HIRES_13,
            sense: 0,
            clut_index: 0,
            comp: 0,
            pending: [0; 3],
            clut: [[0; 3]; 256],
            ariel_config: 8,
        }
    }
}

impl Video {
    /// The picture's size, if the mode register selects a timing and does
    /// not blank it.
    pub fn size(&self) -> Option<(u32, u32)> {
        if self.mode & 0x80 != 0 {
            return None;
        }
        MODES
            .iter()
            .find(|m| m.0 == self.mode & 0x1F)
            .map(|m| (m.1, m.2))
    }

    /// Bits per pixel.
    pub fn bits(&self) -> u32 {
        [1, 2, 4, 8, 16]
            .get(self.depth as usize)
            .copied()
            .unwrap_or(8)
    }

    /// A write to the sense register: bits 0-2 clear drive the lines
    /// (A is bit 2) to the level in bit 3; the lines read back in bits 4-6.
    pub fn write_sense(&mut self, v: u8) {
        let driven = !v & 7;
        let levels = if v & 8 != 0 { driven } else { 0 };
        let lines = self.monitor.sense(driven, levels);
        self.sense = (v & 0x0F) | lines << 4;
    }

    pub fn write_index(&mut self, v: u8) {
        self.clut_index = v;
        self.comp = 0;
    }

    pub fn write_color(&mut self, v: u8) {
        self.pending[self.comp as usize] = v;
        self.comp += 1;
        if self.comp == 3 {
            self.clut[self.clut_index as usize] = self.pending;
            self.clut_index = self.clut_index.wrapping_add(1);
            self.comp = 0;
        }
    }

    /// The colour next read from the colour register.
    pub fn read_color(&mut self) -> u8 {
        let v = self.clut[self.clut_index as usize][self.comp as usize];
        self.comp += 1;
        if self.comp == 3 {
            self.clut_index = self.clut_index.wrapping_add(1);
            self.comp = 0;
        }
        v
    }

    /// The picture as 0x00RRGGBB pixels from the frame buffer in `ram` at
    /// `base`, into `out`; its size, or `None` while the display is off.
    /// Below 8 bits a pixel of n bits selects the colour whose top n bits
    /// it gives and whose other bits are ones (Ariel's indexed modes: a
    /// one-bit pixel is colour 127 or 255). 16 bits are 5:5:5 RGB.
    pub fn render(&self, ram: &[u8], base: usize, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        let (w, h) = self.size()?;
        let bits = self.bits();
        let pitch = (w * bits / 8) as usize;
        out.clear();
        out.reserve((w * h) as usize);
        let rgb = |c: [u8; 3]| u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
        for y in 0..h as usize {
            let row = ram.get(base + y * pitch..base + (y + 1) * pitch);
            let Some(row) = row else {
                out.extend(std::iter::repeat_n(0, w as usize));
                continue;
            };
            if bits == 16 {
                for p in row.as_chunks::<2>().0 {
                    let v = u32::from(u16::from_be_bytes(*p));
                    let c = |s: u32| ((v >> s) & 31) * 255 / 31;
                    out.push(c(10) << 16 | c(5) << 8 | c(0));
                }
                continue;
            }
            let per = 8 / bits;
            let fill = (1u32 << (8 - bits)) - 1;
            for &b in row {
                for k in 0..per {
                    let px = (u32::from(b) << (k * bits)) & 0xFF;
                    let index = (px >> (8 - bits) << (8 - bits)) | fill;
                    out.push(rgb(self.clut[index as usize]));
                }
            }
        }
        Some((w, h))
    }
}
