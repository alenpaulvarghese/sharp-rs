// Writes the 24 megapixel test images: a low-frequency gradient plus mild noise, which
// compresses like a photo rather than like a flat test card.
const sharp = require('sharp');
const fs = require('fs');
const path = require('path');

const out = process.argv[2] || path.join(__dirname, 'images');
fs.mkdirSync(out, { recursive: true });
const [width, height] = [6000, 4000];

(async () => {
  const small = Buffer.alloc(60 * 40 * 3);
  for (let y = 0; y < 40; y++) {
    for (let x = 0; x < 60; x++) {
      const i = (y * 60 + x) * 3;
      small[i] = 127 + 120 * Math.sin(x / 9 + y / 13);
      small[i + 1] = 127 + 120 * Math.sin(x / 7 - y / 5);
      small[i + 2] = 127 + 120 * Math.cos(x / 11 + y / 3);
    }
  }
  const raw = { raw: { width: 60, height: 40, channels: 3 } };
  const pixels = await sharp(small, raw).resize(width, height, { kernel: 'cubic' }).raw().toBuffer();
  const noise = await sharp({ create: { width, height, channels: 3, noise: { type: 'gaussian', mean: 128, sigma: 14 } } }).raw().toBuffer();
  for (let i = 0; i < pixels.length; i++) {
    pixels[i] = Math.max(0, Math.min(255, pixels[i] + noise[i] - 128));
  }
  const image = () => sharp(pixels, { raw: { width, height, channels: 3 } });
  await image().jpeg({ quality: 88 }).toFile(path.join(out, '24mp.jpg'));
  await image().png({ compressionLevel: 4 }).toFile(path.join(out, '24mp.png'));
  await image().webp({ quality: 85 }).toFile(path.join(out, '24mp.webp'));
})();
