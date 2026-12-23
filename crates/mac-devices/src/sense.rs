//! Apple's monitor sense: the three lines (A, B, C) a Macintosh video
//! circuit reads to learn which display is plugged in, as the 8500's
//! Control and the PDM's on-board video read them.

/// An Apple monitor's sense codes: the three lines as read with nothing
/// driven (the standard code), and the extended code (six bits: lines B
/// and C with A driven low, A and C with B low, A and B with C low).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Monitor {
    pub standard: u8,
    pub extended: u8,
}

impl Monitor {
    /// Apple's 13" (and 14") RGB display, 640 x 480 at 66.7 Hz.
    pub const HIRES_13: Monitor = Monitor {
        standard: 6,
        extended: 0x2B,
    };
    /// Apple's 12" RGB display, 512 x 384.
    pub const RGB_12: Monitor = Monitor {
        standard: 2,
        extended: 0x21,
    };
    /// A 17" multiple-scan display (640 x 480 to 1024 x 768).
    pub const MULTISCAN_17: Monitor = Monitor {
        standard: 6,
        extended: 0x0B,
    };
    /// Nothing plugged in.
    pub const NONE: Monitor = Monitor {
        standard: 7,
        extended: 0x3F,
    };

    /// The three sense lines (bit 2 line A, bit 0 line C) with the lines in
    /// `driven` driven to `levels`: a line driven low pulls down the lines
    /// the monitor's cable ties to it.
    pub fn sense(self, driven: u8, levels: u8) -> u8 {
        let x = self.extended;
        let low = driven & !levels & 7;
        match (driven & 7, low) {
            (0b100, 0b100) => (x >> 4) & 3,
            (0b010, 0b010) => ((x >> 3) & 1) << 2 | ((x >> 2) & 1),
            (0b001, 0b001) => (x & 3) << 1,
            _ => (self.standard & !driven | levels & driven) & 7,
        }
    }
}
