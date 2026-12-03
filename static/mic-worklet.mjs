// The microphone's capture (docs/design/2026-12-03-camera-microphone-and-usb.md,
// 4): an AudioWorkletProcessor that hands the page each render quantum of
// what the microphone gives, one Float32Array a channel, and does nothing
// else. Resampling to the remote desktop's rate, the 16-bit conversion and
// the packets are the page's (devices.mjs's micSharer), in pure functions
// node tests. Its name is devices.mjs's MIC_WORKLET_NAME.
//
// What it carries is the person's sound: it is posted to the page alone,
// and nothing here writes a line.
class MicCapture extends AudioWorkletProcessor {
  process(inputs) {
    const input = inputs[0];
    if (input && input.length > 0) {
      // Copies, since the browser reuses its buffers for the next quantum
      // (Web Audio 1.32.4.1.1), transferred rather than copied again.
      const planes = input.map((plane) => plane.slice());
      this.port.postMessage(planes, planes.map((plane) => plane.buffer));
    }
    return true;
  }
}

registerProcessor('remo-mic', MicCapture);
