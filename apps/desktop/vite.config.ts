import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { resolve } from 'node:path';

function stripGlslComments(): Plugin {
  return {
    name: 'vtot-strip-glsl-comments',
    apply: 'build',
    transform(code, id) {
      if (!id.endsWith('/src/liquid/shaders.ts')) return null;
      const minified = code.replace(/`#version 300 es[\s\S]*?`/g, (block) => {
        const inner = block.slice(1, -1);
        const compact = inner
          .split('\n')
          .map((line) => line.replace(/\/\/.*$/, '').trim())
          .filter((line) => line.length > 0)
          .join('\n');
        return `\`${compact}\n\``;
      });
      return { code: minified, map: null };
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), stripGlslComments()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
  },
  build: {
    target: ['es2022', 'chrome114', 'safari16'],
    minify: 'esbuild',
    sourcemap: false,
    rollupOptions: {
      input: {
        main: resolve(__dirname, 'index.html'),
        overlay: resolve(__dirname, 'overlay.html'),
      },
      output: {
        manualChunks(id) {
          if (
            id.includes('/node_modules/react/') ||
            id.includes('/node_modules/react-dom/') ||
            id.includes('/node_modules/scheduler/') ||
            id.includes('/react@') ||
            id.includes('/react-dom@') ||
            id.includes('/scheduler@')
          ) {
            return 'react-vendor';
          }
          if (id.includes('@tanstack/react-virtual') || id.includes('@tanstack/virtual-core')) {
            return 'virtual';
          }
          if (id.includes('lucide-react')) {
            return 'icons';
          }
          if (id.includes('/src/liquid/') && !id.endsWith('.tsx')) {
            return 'liquid';
          }
          return undefined;
        },
      },
    },
  },
});
