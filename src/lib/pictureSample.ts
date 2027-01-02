/** A made-up moving GIF for tests and the browser preview: a bar that walks across in `frames` steps. */
export function sampleGif(w: number, h: number, frames: number): Uint8Array<ArrayBuffer> {
  const le = (n: number) => [n & 255, n >> 8];
  const chars = (s: string) => [...s].map((c) => c.charCodeAt(0));
  const out: number[] = [...chars("GIF89a"), ...le(w), ...le(h), 0x81, 0, 0];
  out.push(0x2b, 0x31, 0x5c, 0xf2, 0xc6, 0x6d, 0x6e, 0xe7, 0xa8, 0, 0, 0); // four colors
  out.push(0x21, 0xff, 11, ...chars("NETSCAPE2.0"), 3, 1, 0, 0, 0); // repeats forever
  for (let f = 0; f < frames; f++) {
    out.push(0x21, 0xf9, 4, 4, 18, 0, 0, 0, 0x2c, 0, 0, 0, 0, ...le(w), ...le(h), 0, 2);
    // Not packed: starting over (4) before every second pixel keeps each code at 3 bits.
    const bytes: number[] = [];
    let bits = 0;
    let n = 0;
    const put = (code: number) => {
      bits |= code << n;
      for (n += 3; n >= 8; n -= 8, bits >>= 8) bytes.push(bits & 255);
    };
    for (let i = 0; i < w * h; i++) {
      if (i % 2 === 0) put(4);
      put(Math.floor(((i % w) * frames) / w) === f ? 1 : Math.floor(i / w) > h * 0.7 ? 2 : 0);
    }
    put(5);
    bytes.push(bits & 255);
    for (let i = 0; i < bytes.length; i += 255) out.push(Math.min(255, bytes.length - i), ...bytes.slice(i, i + 255));
    out.push(0);
  }
  out.push(0x3b);
  return new Uint8Array(out);
}
