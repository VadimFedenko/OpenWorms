// SPDX-License-Identifier: 0BSD
// The main thread grants at most a quarter-second's worth of stereo PCM16.
class MatchPcm extends AudioWorkletProcessor {
  constructor() {
    super();
    this.blocks = [];
    this.clear();
    this.port.onmessage = ({data}) => {
      if (data === null) this.clear(); else this.blocks.push(data);
    };
  }
  clear() {
    const released = this.blocks.reduce((n, block) => n + block.length / 2, 0);
    if (released) this.port.postMessage(released);
    this.blocks.length = 0;
    this.at = 0;
    this.delay = Math.ceil(sampleRate / 50);
  }
  process(_, [channels]) {
    const [left, right] = channels;
    if (!right) return true;
    if (!this.blocks.length) { this.delay = Math.ceil(sampleRate / 50); return true; }
    // One tick of headroom after a gap, also for a single short final sound.
    let pos = Math.min(this.delay, left.length);
    this.delay -= pos;
    while (pos < left.length && this.blocks.length) {
      const block = this.blocks[0];
      const count = Math.min(left.length - pos, (block.length-this.at) / 2);
      for (let i=0; i<count; i++,pos++) {
        left[pos] = block[this.at++] / 32768;
        right[pos] = block[this.at++] / 32768;
      }
      if (this.at === block.length) {
        this.port.postMessage(block.length / 2);
        this.blocks.shift();
        this.at = 0;
      }
    }
    return true;
  }
}
registerProcessor('openworms-pcm', MatchPcm);
