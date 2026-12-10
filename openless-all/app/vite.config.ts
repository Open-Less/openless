import path from 'node:path';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

const appRoot = fileURLToPath(new URL('.', import.meta.url));

function micyouNotices(): Plugin {
  return {
    name: 'micyou-notices',
    apply: 'build',
    generateBundle() {
      for (const notice of [
        'LICENSE',
        'LICENSE-RNNoise.txt',
        'LICENSE-PureVox.txt',
        'LICENSE-AEC7.txt',
        'UPSTREAM.md',
      ]) {
        this.emitFile({
          type: 'asset',
          fileName: `licenses/micyou/${notice}`,
          source: readFileSync(path.join(appRoot, 'crates/micyou-dsp', notice)),
        });
      }
    },
  };
}

const host = process.env.TAURI_DEV_HOST;
const isHarmony = process.env.VITE_OPENLESS_PLATFORM === 'harmony';
const isMobileDev =
  process.env.TAURI_ENV_PLATFORM === 'android' || process.env.TAURI_ENV_PLATFORM === 'ios';

export default defineConfig(async () => ({
  plugins: [react(), tailwindcss(), micyouNotices()],
  resolve: {
    dedupe: ['react', 'react-dom', 'react-i18next', 'i18next'],
    alias: {
      '@android': path.resolve(appRoot, '../android/frontend'),
      '@': path.resolve(appRoot, 'third_party/rare-ui'),
    },
  },
  clearScreen: false,
  ...(!isHarmony && !isMobileDev
    ? { optimizeDeps: { entries: ['index.html', 'ask-window/index.html'] } }
    : {}),
  server: {
    fs: { allow: [appRoot, path.resolve(appRoot, '../android/frontend')] },
    port: 1420,
    strictPort: true,
    host: isMobileDev ? '0.0.0.0' : host || false,
    hmr: isMobileDev
      ? { protocol: 'ws', host: host || '0.0.0.0', port: 1421 }
      : host
        ? { protocol: 'ws', host, port: 1421 }
        : undefined,
    watch: { ignored: ['**/src-tauri/**', '**/target/**'] },
    proxy: {
      '/__openless_dev/orcarouter/models': {
        target: 'https://api.orcarouter.ai',
        changeOrigin: true,
        rewrite: () => '/v1/models',
      },
    },
  },
  envPrefix: ['VITE_', 'TAURI_'],
  build: {
    ...(isHarmony
      ? {
          modulePreload: false,
          cssCodeSplit: false,
          rollupOptions: { output: { format: 'iife' as const, inlineDynamicImports: true } },
        }
      : !isMobileDev
        ? {
            rollupOptions: {
              input: {
                main: path.join(appRoot, 'index.html'),
                askWindow: path.join(appRoot, 'ask-window/index.html'),
              },
              output: {
                manualChunks(id) {
                  if (!id.includes('node_modules')) return undefined;
                  if (id.includes('/react-dom/') || id.includes('/react/') || id.includes('/scheduler/')) {
                    return 'vendor-react';
                  }
                  if (id.includes('/framer-motion/') || id.includes('/motion-dom/') || id.includes('/motion-utils/')) {
                    return 'vendor-motion';
                  }
                  if (id.includes('/i18next') || id.includes('/react-i18next')) {
                    return 'vendor-i18n';
                  }
                  if (id.includes('/lucide-react/')) {
                    return 'vendor-icons';
                  }
                  if (id.includes('/budoux/')) {
                    return 'vendor-budoux';
                  }
                  return undefined;
                },
              },
            },
          }
        : {}),
    target: process.env.TAURI_PLATFORM === 'windows' ? 'chrome105' : 'safari13',
    minify: !process.env.TAURI_DEBUG ? 'esbuild' : false,
    sourcemap: !!process.env.TAURI_DEBUG,
  },
}));
