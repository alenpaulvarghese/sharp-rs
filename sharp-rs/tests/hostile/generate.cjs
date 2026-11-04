// Regenerates the seed images that hostile.rs corrupts and truncates, using
// Node's sharp: `npm install sharp && node generate.cjs`. The seeds are tiny on
// purpose, so that sweeping every byte of every file stays quick.
const sharp = require('sharp');
const fs = require('fs');

const W = 24, H = 16;
const pixels = Buffer.alloc(W * H * 3);
for (let y = 0; y < H; y++) {
  for (let x = 0; x < W; x++) {
    const i = (y * W + x) * 3;
    pixels[i] = x * 10; pixels[i + 1] = y * 15; pixels[i + 2] = (x * y) & 255;
  }
}
const base = () => sharp(pixels, { raw: { width: W, height: H, channels: 3 } });
const frame = (r) => sharp({ create: { width: 16, height: 16, channels: 3, background: { r, g: 0, b: 0 } } }).png().toBuffer();

(async () => {
  const out = (name) => `seeds/${name}`;
  await base().jpeg().toFile(out('baseline.jpg'));
  await base().jpeg({ progressive: true }).toFile(out('progressive.jpg'));
  await base().withMetadata({ orientation: 6 }).jpeg().toFile(out('orientation-6.jpg'));
  await base().toColourspace('cmyk').jpeg().toFile(out('cmyk.jpg'));
  await base().png().toFile(out('plain.png'));
  await base().withIccProfile('p3').png().toFile(out('icc-profile.png'));
  await base().withIccProfile('p3').jpeg().toFile(out('icc-profile.jpg'));
  await base().png({ interlace: true }).toFile(out('interlaced.png'));
  await base().ensureAlpha(0.5).png().toFile(out('alpha.png'));
  await base().toColourspace('rgb16').png().toFile(out('rgb16.png'));
  await base().webp().toFile(out('lossy.webp'));
  await base().webp({ lossless: true }).toFile(out('lossless.webp'));
  await base().avif({ effort: 0 }).toFile(out('image.avif'));
  await base().gif().toFile(out('plain.gif'));
  await base().tiff().toFile(out('plain.tif'));
  const frames = [await frame(0), await frame(120), await frame(250)];
  await sharp(frames, { join: { animated: true } }).gif().toFile(out('animated.gif'));
  await sharp(frames, { join: { animated: true } }).webp().toFile(out('animated.webp'));
  await sharp(frames, { join: { animated: true } }).tiff().toFile(out('multipage.tif'));
  fs.writeFileSync(out('plain.svg'),
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}"><rect width="${W}" height="${H}" fill="red"/><circle cx="12" cy="8" r="5" fill="blue"/></svg>`);

  // 12 MB of XML comment, which deflates to about 12 KB.
  const bomb = Buffer.concat([
    Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><!--'),
    Buffer.alloc(12 * 1024 * 1024, 'A'),
    Buffer.from('--></svg>'),
  ]);
  fs.writeFileSync(out('bomb.svgz'), require('zlib').gzipSync(bomb, { level: 9 }));
})();
