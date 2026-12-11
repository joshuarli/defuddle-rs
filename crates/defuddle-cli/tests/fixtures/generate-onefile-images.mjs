import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Use joshuarli/extensions e02a17d0276aaf6b0ecd1bb2662da447014a4e1b.
// Run with Node 24: node generate-onefile-images.mjs /path/to/extensions onefile-images.u.zip.html
const [extensions, output] = process.argv.slice(2);
const ownerSource = (file) => pathToFileURL(resolve(extensions, 'onefile-core', 'src', file)).href;
const { buildPolyglot } = await import(ownerSource('polyglot.ts'));
const { resourceEntryName } = await import(ownerSource('filename.ts'));
const { missingResourceToken } = await import(ownerSource('inject/capture.ts'));

const sourceUrl = 'https://archive.example.test/guides/article';
const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==', 'base64');
const variants = ['/images/pixel.png', '/images/pixel.png?density=2'];
const resources = variants.map((url, index) => ({
  name: resourceEntryName(index, new URL(url, sourceUrl).href, 'image/png'), mime: 'image/png', data: png,
}));
const archive = buildPolyglot({
  pageHtml: `<!doctype html><html lang="en"><head><title>Offline archive field notes</title></head>
  <body><article><h1>Offline archive field notes</h1>
  <p>This deliberately small article checks that archived artwork is available offline. Each figure uses the relative resource references written by Onefile after capture. The two archive entries retain the exact same original PNG bytes even though the capture referenced two different source URLs.</p>
  <p><img src="${resources[0].name}" data-src="https://archive.example.test/images/stale-lazy.png"
      data-srcset="https://archive.example.test/images/stale-lazy.png 2x" alt="First capture"></p>
  <p>Separate captions and paragraphs keep the variants in the extracted content. The second figure also appears as the higher density source in the saved markup.</p>
  <p><picture><source srcset="https://archive.example.test/images/uncaptured.png 1200w, ${resources[1].name} 600w">
      <img src="${missingResourceToken}" alt="Variant capture"></picture></p>
  <p>The final figure is intentionally missing and should never point to a remote request when this Markdown is displayed.</p>
  <p><img src="${missingResourceToken}" data-lazy-src="https://archive.example.test/images/missing.png" alt="Missing photograph"></p>
  </article></body></html>`,
  loaderSource: '',
  sourceUrl,
  capturedAtMs: 1_776_009_600_000,
  resources,
  unresolved: [{url: new URL('/images/missing.png', sourceUrl).href, reason: 'Fixture resource missing'}],
});
writeFileSync(output, archive.fileBytes);
