import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

const target = process.env.RESHUB_URL || 'http://127.0.0.1:8080'

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      '/api': { target, ws: true },
      '/files': target,
      '/rss': target,
      '/dav': target,
    },
  },
  build: {
    chunkSizeWarningLimit: 2000,
    rollupOptions: {
      output: {
        manualChunks: { antd: ['antd', '@ant-design/icons'], hls: ['hls.js'] },
      },
    },
  },
  test: { environment: 'node' },
})
