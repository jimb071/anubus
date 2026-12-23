//! MOS/Rockwell 6522 VIA, as wired in 68k Macs (clocked at CPU clock / 10).

/// Interrupt flag bits (IFR/IER).
pub const IRQ_CA2: u8 = 0x01;
pub const IRQ_CA1: u8 = 0x02;
pub const IRQ_SR: u8 = 0x04;
pub const IRQ_CB2: u8 = 0x08;
pub const IRQ_CB1: u8 = 0x10;
pub const IRQ_T2: u8 = 0x20;
pub const IRQ_T1: u8 = 0x40;

/// CPU cycles per VIA clock tick.
pub const CPU_CYCLES_PER_TICK: u32 = 10;

fn pb7_high() -> bool {
    true
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Via6522 {
    pub ora: u8,
    pub orb: u8,
    pub ddra: u8,
    pub ddrb: u8,
    /// Levels driven onto input pins by the outside world.
    pub pa_in: u8,
    pub pb_in: u8,
    pub sr: u8,
    pub acr: u8,
    pub pcr: u8,
    pub ifr: u8,
    pub ier: u8,
    /// Level of PB7 when timer 1 drives it (ACR bit 7).
    #[serde(default = "pb7_high")]
    t1_pb7: bool,
    t1: i32,
    t1_latch: u16,
    t1_armed: bool,
    t2: i32,
    t2_latch_lo: u8,
    t2_armed: bool,
    tick_accum: u32,
    /// Set when the shift register is written (consumed by the ADB glue).
    pub sr_written: bool,
}

impl Via6522 {
    pub fn new() -> Self {
        let mut v = Via6522::default();
        v.reset();
        v
    }

    pub fn reset(&mut self) {
        *self = Via6522 {
            pa_in: self.pa_in,
            pb_in: self.pb_in,
            t1: 0xFFFF,
            t1_pb7: true,
            t2: 0xFFFF,
            t1_latch: 0xFFFF,
            ..Via6522::default()
        };
    }

    /// Level of the IRQ output.
    pub fn irq(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    pub fn raise(&mut self, bits: u8) {
        self.ifr |= bits & 0x7F;
    }

    /// Port A pin levels (outputs where DDR=1, else external input).
    pub fn pa_pins(&self) -> u8 {
        (self.ora & self.ddra) | (self.pa_in & !self.ddra)
    }

    pub fn pb_pins(&self) -> u8 {
        let pins = (self.orb & self.ddrb) | (self.pb_in & !self.ddrb);
        if self.acr & 0x80 != 0 {
            // Timer 1 drives PB7: low from the load, high (one-shot) at the
            // time-out, or toggling at every time-out (free-run).
            (pins & 0x7F) | if self.t1_pb7 { 0x80 } else { 0 }
        } else {
            pins
        }
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 0xF {
            0 => self.pb_pins(),
            1 => {
                self.ifr &= !(IRQ_CA1 | IRQ_CA2);
                self.pa_pins()
            }
            2 => self.ddrb,
            3 => self.ddra,
            4 => {
                self.ifr &= !IRQ_T1;
                self.t1 as u8
            }
            5 => (self.t1 >> 8) as u8,
            6 => self.t1_latch as u8,
            7 => (self.t1_latch >> 8) as u8,
            8 => {
                self.ifr &= !IRQ_T2;
                self.t2 as u8
            }
            9 => (self.t2 >> 8) as u8,
            10 => {
                self.ifr &= !IRQ_SR;
                self.sr
            }
            11 => self.acr,
            12 => self.pcr,
            13 => self.ifr & 0x7F | if self.irq() { 0x80 } else { 0 },
            14 => self.ier | 0x80,
            _ => self.pa_pins(),
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        match reg & 0xF {
            0 => self.orb = val,
            1 => {
                self.ora = val;
                self.ifr &= !(IRQ_CA1 | IRQ_CA2);
            }
            2 => self.ddrb = val,
            3 => self.ddra = val,
            4 | 6 => self.t1_latch = (self.t1_latch & 0xFF00) | u16::from(val),
            5 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | (u16::from(val) << 8);
                self.t1 = i32::from(self.t1_latch);
                self.ifr &= !IRQ_T1;
                self.t1_armed = true;
                self.t1_pb7 = false;
            }
            7 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | (u16::from(val) << 8);
                self.ifr &= !IRQ_T1;
            }
            8 => self.t2_latch_lo = val,
            9 => {
                self.t2 = i32::from(u16::from(val) << 8 | u16::from(self.t2_latch_lo));
                self.ifr &= !IRQ_T2;
                self.t2_armed = true;
            }
            10 => {
                self.sr = val;
                self.sr_written = true;
                self.ifr &= !IRQ_SR;
            }
            11 => self.acr = val,
            12 => self.pcr = val,
            13 => self.ifr &= !(val & 0x7F),
            14 => {
                if val & 0x80 != 0 {
                    self.ier |= val & 0x7F;
                } else {
                    self.ier &= !(val & 0x7F);
                }
            }
            _ => self.ora = val,
        }
    }

    /// Advance by `cpu_cycles` CPU clocks.
    pub fn advance(&mut self, cpu_cycles: u32) {
        self.tick_accum += cpu_cycles;
        while self.tick_accum >= CPU_CYCLES_PER_TICK {
            self.tick_accum -= CPU_CYCLES_PER_TICK;
            self.tick();
        }
    }

    fn tick(&mut self) {
        // Timer 1.
        if self.t1 == 0 {
            if self.t1_armed {
                self.ifr |= IRQ_T1;
                if self.acr & 0x40 == 0 {
                    self.t1_armed = false; // one-shot
                    self.t1_pb7 = true;
                } else {
                    self.t1_pb7 = !self.t1_pb7;
                }
            }
            // Free-run reloads from the latch; period is latch + 2 ticks.
            self.t1 = if self.acr & 0x40 != 0 {
                i32::from(self.t1_latch) + 1
            } else {
                0xFFFF
            };
        } else {
            self.t1 -= 1;
        }
        // Timer 2 (one-shot interval mode).
        if self.t2 == 0 {
            if self.t2_armed {
                self.ifr |= IRQ_T2;
                self.t2_armed = false;
            }
            self.t2 = 0xFFFF;
        } else {
            self.t2 -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer1_one_shot_fires_once() {
        let mut v = Via6522::new();
        v.write(14, 0xC0); // enable T1
        v.write(4, 0x0A);
        v.write(5, 0x00); // start: 10
        assert!(!v.irq());
        v.advance(10 * 10);
        assert!(!v.irq());
        v.advance(10 * 2);
        assert!(v.irq());
        assert_eq!(v.read(13) & 0xC0, 0xC0);
        v.read(4); // reading the low counter clears the flag
        assert!(!v.irq());
        v.advance(10 * 1000);
        assert!(!v.irq());
    }

    #[test]
    fn timer1_drives_pb7_when_acr_bit_7_is_set() {
        let mut v = Via6522::new();
        v.write(11, 0xC0); // free-run, PB7 output
        v.write(4, 0x04);
        v.write(5, 0x00);
        assert_eq!(v.pb_pins() & 0x80, 0, "low after the load");
        let mut levels = Vec::new();
        for _ in 0..40 {
            v.advance(10);
            levels.push(v.pb_pins() & 0x80);
        }
        let toggles = levels.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(toggles >= 5, "PB7 toggles at every time-out: {levels:?}");
        v.pb_in = 0x80;
        v.write(11, 0x40);
        assert_ne!(v.pb_pins() & 0x80, 0, "an input pin again");
    }

    #[test]
    fn timer1_free_run_repeats() {
        let mut v = Via6522::new();
        v.write(11, 0x40);
        v.write(4, 0x04);
        v.write(5, 0x00);
        let mut fires = 0;
        for _ in 0..60 {
            v.advance(10);
            if v.read(13) & 0x40 != 0 {
                fires += 1;
                v.read(4);
            }
        }
        assert_eq!(fires, 10); // period = latch + 2 = 6 ticks
    }

    #[test]
    fn timer2_and_ier() {
        let mut v = Via6522::new();
        v.write(8, 0x05);
        v.write(9, 0x00);
        v.advance(10 * 7);
        assert_eq!(v.read(13) & 0x20, 0x20);
        assert!(!v.irq()); // not enabled
        v.write(14, 0xA0);
        assert!(v.irq());
        v.write(13, 0x20);
        assert!(!v.irq());
    }

    #[test]
    fn port_pins_follow_ddr() {
        let mut v = Via6522::new();
        v.pa_in = 0xFF;
        v.write(3, 0x0F);
        v.write(1, 0x05);
        assert_eq!(v.read(1), 0xF5);
    }
}
