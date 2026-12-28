import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import path from 'path'

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
    conditions: ['browser', 'module', 'import', 'default'],
  },
  optimizeDeps: {
    esbuildOptions: {
      define: {
        global: 'globalThis',
      },
    },
  },
  server: {
    host: '0.0.0.0',  // Listen on all network interfaces (accessible from other PCs)
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://localhost:8080',  // Local dev: direct to reminisce (no nginx)
        changeOrigin: true,
        secure: false,
        // NOTE: no rewrite — the backend mounts everything under the /api scope, so
        // requests must reach it with the /api prefix intact (matches nginx routing).
      },
    },
  },
})
