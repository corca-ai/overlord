// Run against the Vite dev server: node tests/browser/terminal-contrast.mjs
import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const browser = await chromium.launch({
  executablePath: process.env.CHROME || '/usr/bin/google-chrome',
  args: ['--no-sandbox'],
});
try {
  for (const theme of ['light', 'dark']) {
    await checkTheme(theme);
  }
} finally {
  await browser.close();
}

async function checkTheme(theme) {
  for (const width of [1280, 390]) {
    const page = await browser.newPage({ viewport: { width, height: 800 }, deviceScaleFactor: 1 });
    if (process.env.CONTRAST_BASELINE)
      await page.route('**/src/terminal.ts', async (route) => {
        const response = await route.fetch();
        const body = (await response.text()).replace(
          '.map((cell) => contrastCell(cell, this.colors.config.bgColor))',
          '',
        );
        await route.fulfill({ response, body });
      });
    await page.addInitScript(instrument);
    await page.goto(`http://127.0.0.1:5178/design.html?only=terminal-recordings&theme=${theme}`);
    await page.waitForSelector('[data-area="terminal-recordings"] canvas');
    await page.waitForTimeout(1000);
    await scrollSamples(page);
    const samples = await page.evaluate(() => window.samples);
    for (const specimen of [0, 1]) {
      const measured = samples.filter((sample) => sample.specimen === specimen);
      const bad = measured.filter((sample) => sample.ratio < 4.5);
      console.log(theme, width, specimen, 'painted:', measured.length, 'below 4.5:', bad.length);
      assert.ok(measured.length > 100, 'each recording must paint text');
      if (!process.env.CONTRAST_BASELINE) assert.equal(bad.length, 0);
      else if (theme === 'light' && specimen === 0) assert.ok(bad.length > 0, 'baseline must detect the defect');
    }
    await page.close();
  }
}

async function scrollSamples(page) {
  for (const sample of await page.locator('.sample').all()) {
    const max = await sample.evaluate((el) => el.scrollHeight - el.clientHeight);
    for (let top = 0; top <= max + 360; top += 300) {
      await sample.evaluate((el, value) => {
        el.scrollTop = value;
      }, top);
      await page.waitForTimeout(40);
      await sample.evaluate((el) => {
        el.scrollLeft = el.scrollWidth;
      });
      await page.waitForTimeout(40);
      await sample.evaluate((el) => {
        el.scrollLeft = 0;
      });
    }
  }
}

function instrument() {
  window.samples = [];
  // The original is explicitly called with its canvas context below.
  // oxlint-disable-next-line typescript/unbound-method
  const original = CanvasRenderingContext2D.prototype.fillText;
  CanvasRenderingContext2D.prototype.fillText = function (text, x, y, ...rest) {
    if (this.canvas.parentElement?.classList.contains('root') && text.trim()) {
      const bg = this.getImageData(Math.floor(x + 1), Math.floor(y - 8), 1, 1).data;
      const color = this.fillStyle;
      if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) {
        const fg = [1, 3, 5].map((n) => parseInt(color.slice(n, n + 2), 16));
        const mix = fg.map((v, i) => Math.round(v * this.globalAlpha + bg[i] * (1 - this.globalAlpha)));
        const lum = (c) =>
          c
            .map((v) => v / 255)
            .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
            .reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
        const a = lum(mix),
          b = lum([...bg].slice(0, 3));
        window.samples.push({
          specimen: [...document.querySelectorAll('.sample')].indexOf(this.canvas.closest('.sample')),
          ratio: (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05),
          text,
          color,
          bg: [...bg].slice(0, 3),
        });
      }
    }
    return original.call(this, text, x, y, ...rest);
  };
}
