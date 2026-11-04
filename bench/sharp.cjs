// The same scenarios as src/main.rs, on Node's sharp.
const sharp = require('sharp');
const path = require('path');

const [scenario, dir] = process.argv.slice(2);
const file = (name) => path.join(dir, name);
const [jpg, png, webp] = ['24mp.jpg', '24mp.png', '24mp.webp'].map(file);
const thumbnail = (input) => sharp(input).resize({ width: 800 }).jpeg({ quality: 80 }).toBuffer();
const many = async (count) => (await Promise.all(Array.from({ length: count }, () => thumbnail(jpg))))[0];

const scenarios = {
  baseline: async () => Buffer.alloc(0),
  'thumbnail-jpeg': () => thumbnail(jpg),
  'thumbnail-png': () => thumbnail(png),
  'thumbnail-webp': () => thumbnail(webp),
  'half-size': () => sharp(jpg).resize({ width: 3000 }).jpeg({ quality: 80 }).toBuffer(),
  'rotate-resize': () => sharp(jpg).rotate(90).resize({ width: 800 }).jpeg({ quality: 80 }).toBuffer(),
  transcode: () => sharp(png).jpeg({ quality: 80 }).toBuffer(),
  'concurrent-16': () => many(16),
  'concurrent-64': () => many(64),
};

(async () => {
  const start = process.hrtime.bigint();
  const output = await scenarios[scenario]();
  console.log(Number(process.hrtime.bigint() - start) / 1e9, output.length);
})();
