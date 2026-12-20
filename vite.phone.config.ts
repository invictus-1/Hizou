// The phone's page (src/phone). android/build.ps1 puts it into the app; `npm run dev:phone` shows it
// in a browser with a made-up library (tests/phone-mock.ts), which is never in the real one.
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

/** Made-up pictures, for looking at the pages in a browser. */
const pictures = {
  name: 'pictures',
  configureServer(server: any) {
    server.middlewares.use('/vault', (req: any, res: any) => {
      const n = Number(/(\d+)(?:\.\w+)?(?:\?|$)/.exec(req.url)?.[1] ?? 0), hue = (n * 47) % 360;
      if (req.url.includes('/sprite/')) {
        // Thirty-six moments of a made-up video, six in a row, upright for every third one.
        const h = (n - 1) % 12 ? 90 : 284, all = Array.from({ length: 36 }, (_, i) => [i, (i % 6) * 160, Math.floor(i / 6) * h]), time = (s: number) => new Date(s * 1000).toISOString().slice(11, 23);
        if (req.url.includes('.vtt')) return res.end('WEBVTT\n\n' + all.map(([i, x, y]) => `${time(i * 20)} --> ${time(i * 20 + 20)}\n${n}.jpg#xywh=${x},${y},160,${h}\n`).join('\n'));
        res.setHeader('Content-Type', 'image/svg+xml');
        return res.end(`<svg xmlns="http://www.w3.org/2000/svg" width="960" height="${h * 6}">${all.map(([i, x, y]) => `<g transform="translate(${x} ${y})"><rect width="160" height="${h}" fill="hsl(${hue + i * 8} 50% ${25 + i}%)"/><circle cx="${10 + i * 4}" cy="${h / 2}" r="14" fill="#fff"/><text x="80" y="${h - 12}" font-size="16" text-anchor="middle" fill="#fff" font-family="sans-serif">${i + 1}</text></g>`).join('')}</svg>`);
      }
      const [, w, h] = /\?(\d+)x(\d+)/.exec(req.url) ?? [0, 1200, 1800 - (n % 3) * 500];
      res.setHeader('Content-Type', 'image/svg+xml');
      res.end(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 100 100" preserveAspectRatio="xMidYMid slice"><defs><linearGradient id="g" x2="0" y2="1"><stop stop-color="hsl(${hue} 60% 62%)"/><stop offset="1" stop-color="hsl(${hue + 50} 55% 28%)"/></linearGradient></defs><rect width="100" height="100" fill="url(#g)"/><circle cx="${20 + (n % 6) * 12}" cy="26" r="9" fill="#fff" opacity=".85"/><path d="M0 78L26 ${44 + n % 14} 48 70 70 ${40 + n % 20} 100 74V100H0z" fill="hsl(${hue + 80} 45% 20%)"/><text x="50" y="92" font-size="8" text-anchor="middle" fill="#fff" font-family="sans-serif">${n}</text></svg>`);
    });
  },
};

export default defineConfig(({ command }) => ({
  root: 'phone',
  define: command === 'serve' ? { 'import.meta.env.VITE_VAULT': '"/vault"' } : {},
  plugins: [react(), ...(command === 'serve' ? [pictures] : [])],
  clearScreen: false,
  server: { port: 1431, strictPort: true, fs: { allow: ['..'] } },
  build: { target: 'chrome110', outDir: '../dist-phone', emptyOutDir: true, sourcemap: false },
}));
