// Send 20 ms mono blocks to the level detector, never monitor the mic through the speakers.
class VoiceInput extends AudioWorkletProcessor {
  block = new Float32Array(Math.round(sampleRate / 50));
  used = 0;
  process(inputs) {
    const samples = inputs[0]?.[0];
    if (samples) for (const sample of samples) {
      this.block[this.used++] = sample;
      if (this.used === this.block.length) {
        this.port.postMessage(this.block);
        this.used = 0;
      }
    }
    return true;
  }
}
registerProcessor("voice-input", VoiceInput);
