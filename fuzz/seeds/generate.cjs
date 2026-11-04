// Regenerates the fuzz seed images and manifest.tsv with Node's sharp:
//   NODE_PATH=/path/to/node_modules node generate.cjs
// manifest.tsv columns: file, kind, width, height, exif orientation (1 if none).
const sharp = require('sharp');
const fs = require('fs');
const path = require('path');

const out = __dirname;
const manifest = [];

// A pattern where every quadrant, edge and diagonal looks different, so flips
// and rotations are visible, with soft gradients so encoders have real work.
function pattern(w, h, channels) {
  const buf = Buffer.alloc(w * h * channels);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * channels;
      const v = [
        Math.round((x / Math.max(w - 1, 1)) * 255),
        Math.round((y / Math.max(h - 1, 1)) * 255),
        (x + y) % 16 < 8 ? 40 : 220,
        x < w / 2 && y < h / 2 ? 255 : 128,
      ];
      for (let c = 0; c < channels; c++) buf[i + c] = v[c % 4];
    }
  }
  return buf;
}
const raw = (w, h, channels) => sharp(pattern(w, h, channels), { raw: { width: w, height: h, channels } });

async function add(file, kind, image, orientation = 1) {
  const buffer = await image.toBuffer();
  const meta = await sharp(buffer).metadata();
  fs.writeFileSync(path.join(out, file), buffer);
  manifest.push([file, kind, meta.width, meta.height, orientation].join('\t'));
}

(async () => {
  // JPEG: large enough to exercise shrink-on-load, plus every colour type.
  await add('photo.jpg', 'jpeg', raw(320, 240, 3).jpeg({ quality: 70 }));
  await add('small.jpg', 'jpeg', raw(64, 48, 3).jpeg({ quality: 85, chromaSubsampling: '4:2:0' }));
  await add('444.jpg', 'jpeg', raw(64, 48, 3).jpeg({ quality: 90, chromaSubsampling: '4:4:4' }));
  await add('progressive.jpg', 'jpeg', raw(97, 63, 3).jpeg({ progressive: true }));
  await add('grey.jpg', 'jpeg', raw(64, 48, 3).greyscale().jpeg());
  await add('cmyk.jpg', 'jpeg', raw(64, 48, 3).toColourspace('cmyk').jpeg({ quality: 90 }));
  await add('p3.jpg', 'jpeg', raw(64, 48, 3).withIccProfile('p3').jpeg());
  for (const o of [2, 3, 5, 6, 8]) {
    await add(`orient${o}.jpg`, 'jpeg', raw(80, 60, 3).jpeg({ quality: 90 }).withMetadata({ orientation: o }), o);
  }
  await add('orient6-big.jpg', 'jpeg', raw(320, 240, 3).jpeg({ quality: 60 }).withMetadata({ orientation: 6 }), 6);
  await add('wide.jpg', 'jpeg', raw(200, 1, 3).jpeg());
  await add('tall.jpg', 'jpeg', raw(1, 200, 3).jpeg());

  // PNG: every colour type and depth.
  await add('rgb.png', 'png', raw(64, 48, 3).png());
  await add('rgba.png', 'png', raw(64, 48, 4).png());
  await add('rgba16.png', 'png', raw(48, 32, 4).toColourspace('rgb16').png());
  await add('rgb16.png', 'png', raw(64, 48, 3).toColourspace('rgb16').png());
  await add('grey.png', 'png', raw(64, 48, 3).greyscale().toColourspace('b-w').png());
  await add('grey16.png', 'png', raw(64, 48, 3).greyscale().toColourspace('grey16').png());
  await add('grey-alpha.png', 'png', raw(64, 48, 2).toColourspace('b-w').png());
  await add('palette.png', 'png', raw(64, 48, 3).png({ palette: true, colours: 16 }));
  await add('interlaced.png', 'png', raw(63, 47, 3).png({ progressive: true }));
  await add('p3.png', 'png', raw(64, 48, 3).withIccProfile('p3').png());
  await add('1x1.png', 'png', raw(1, 1, 4).png());
  await add('tall.png', 'png', raw(1, 200, 4).png());
  // Taller than libvips' sequential read buffer (about 1024 lines), the only way
  // to reach out of order read errors. Narrow, so they stay small and fast.
  await add('over-buffer.png', 'png', raw(8, 1300, 3).png());
  await add('over-buffer.jpg', 'jpeg', raw(16, 1300, 3).jpeg());
  await add('wide.png', 'png', raw(200, 1, 3).png());

  // WebP, AVIF, GIF, TIFF.
  await add('photo.webp', 'webp', raw(320, 240, 3).webp({ quality: 60 }));
  await add('alpha.webp', 'webp', raw(64, 48, 4).webp({ quality: 80 }));
  await add('lossless.webp', 'webp', raw(64, 48, 3).webp({ lossless: true }));
  await add('small.avif', 'avif', raw(64, 48, 3).avif({ quality: 50, effort: 0 }));
  await add('alpha.avif', 'avif', raw(48, 32, 4).avif({ quality: 50, effort: 0 }));
  await add('static.gif', 'gif', raw(64, 48, 3).gif());
  const frame = (r, w, h) => sharp({ create: { width: w, height: h, channels: 3, background: { r, g: 0, b: 0 } } }).png().toBuffer();
  await add('animated.gif', 'gif', sharp([await frame(255, 32, 24), await frame(128, 32, 24), await frame(0, 32, 24)], { join: { animated: true } }).gif());
  await add('rgb.tiff', 'tiff', raw(64, 48, 3).tiff());
  await add('tiled.tiff', 'tiff', raw(80, 60, 3).tiff({ tile: true, tileWidth: 16, tileHeight: 16 }));
  await add('rgba16.tiff', 'tiff', raw(48, 32, 4).toColourspace('rgb16').tiff());
  await add('cmyk.tiff', 'tiff', raw(48, 32, 3).toColourspace('cmyk').tiff());

  // SVG.
  const svgs = {
    'basic.svg': '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="75"><rect width="100" height="75" fill="#fc0"/><circle cx="30" cy="30" r="20" fill="#08f"/><path d="M0 75 L100 0" stroke="#000" stroke-width="3"/></svg>',
    'viewbox.svg': '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><rect width="20" height="20" fill="red"/><rect x="20" width="20" height="20" fill="blue"/></svg>',
    'gradient.svg': '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="48"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f" stop-opacity=".3"/></linearGradient><filter id="b"><feGaussianBlur stdDeviation="2"/></filter></defs><rect width="64" height="48" fill="url(#g)" filter="url(#b)"/><g transform="rotate(20 32 24)"><ellipse cx="32" cy="24" rx="20" ry="8" fill="none" stroke="#0a0"/></g></svg>',
  };
  for (const [file, text] of Object.entries(svgs)) {
    await add(file, 'svg', sharp(Buffer.from(text)));
    fs.writeFileSync(path.join(out, file), text); // keep the SVG as written, not re-encoded
  }

  fs.writeFileSync(path.join(out, 'manifest.tsv'), manifest.join('\n') + '\n');
  console.log(manifest.length, 'seeds');
})();
