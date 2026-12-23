// AudioWorklet: pulls the Mac's 22,254.5 Hz mono samples from a ring buffer and
// resamples (linear interpolation) to the AudioContext rate.
class MacSound extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.srcRate = options.processorOptions.sourceRate;
    this.capacity = Math.ceil(this.srcRate * 0.5); // 500 ms ring
    this.ring = new Float32Array(this.capacity);
    this.read = 0; // integer read index
    this.frac = 0; // fractional position between read and read+1
    this.count = 0; // samples queued
    this.last = 0;
    this.port.onmessage = (e) => {
      const data = e.data; // Float32Array
      for (let i = 0; i < data.length; i++) {
        if (this.count === this.capacity) { // overrun: drop the oldest
          this.read = (this.read + 1) % this.capacity;
          this.count--;
        }
        this.ring[(this.read + this.count) % this.capacity] = data[i];
        this.count++;
      }
    };
  }

  process(_inputs, outputs) {
    const out = outputs[0][0];
    const step = this.srcRate / sampleRate;
    for (let i = 0; i < out.length; i++) {
      if (this.count >= 2) {
        const a = this.ring[this.read];
        const b = this.ring[(this.read + 1) % this.capacity];
        this.last = a + (b - a) * this.frac;
        this.frac += step;
        while (this.frac >= 1 && this.count > 1) {
          this.frac -= 1;
          this.read = (this.read + 1) % this.capacity;
          this.count--;
        }
      } else {
        this.last *= 0.98; // underrun: fade out instead of clicking
      }
      out[i] = this.last;
    }
    return true;
  }
}
registerProcessor("mac-sound", MacSound);
