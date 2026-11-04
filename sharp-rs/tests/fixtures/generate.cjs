// Regenerates these fixtures using Node's sharp: `npm install sharp && node generate.cjs`
const sharp = require('sharp');

// 40x20 with a red left half and a blue right half.
const halves = () => {
  const pixels = Buffer.alloc(40 * 20 * 3);
  for (let y = 0; y < 20; y++) {
    for (let x = 0; x < 40; x++) {
      pixels[(y * 40 + x) * 3 + (x < 20 ? 0 : 2)] = 255;
    }
  }
  return sharp(pixels, { raw: { width: 40, height: 20, channels: 3 } });
};

const frame = (r) => sharp({ create: { width: 8, height: 8, channels: 3, background: { r, g: 0, b: 0 } } }).png().toBuffer();

(async () => {
  await halves().jpeg({ quality: 100, chromaSubsampling: '4:4:4' }).withMetadata({ orientation: 6 }).toFile('orientation-6.jpg');
  await halves().toColourspace('cmyk').jpeg({ quality: 100 }).toFile('cmyk.jpg');
  await halves().withIccProfile('p3').png().toFile('display-p3.png');
  await halves().toColourspace('rgb16').png().toFile('rgb16.png');
  await halves().greyscale().toColourspace('b-w').png().toFile('grey.png');
  await halves().tiff().toFile('rgb.tiff');
  await sharp([await frame(255), await frame(0)], { join: { animated: true } }).gif().toFile('animated.gif');
})();
