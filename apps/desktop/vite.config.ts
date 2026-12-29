import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { resolve } from 'node:path';

export default defineConfig({
  plugins: [react(), tailwindcss()],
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
          if (id.includes('framer-motion') || id.includes('/motion')) {
            return 'motion';
          }
          if (id.includes('@tanstack/react-virtual') || id.includes('@tanstack/virtual-core')) {
            return 'virtual';
          }
          if (id.includes('lucide-react')) {
            return 'icons';
          }
          if (id.includes('/src/liquid/')) {
            return 'liquid';
          }
          return undefined;
        },
      },
    },
  },
});
