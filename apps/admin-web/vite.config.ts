import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vitest/config'
import type { ProxyOptions } from 'vite'
import vue from '@vitejs/plugin-vue'

const apiTarget = process.env.VITE_API_PROXY_TARGET || 'http://127.0.0.1:8080'

/**
 * 后台公开表单沙盒的 Host/Origin 代理适配（仅作用于本地 Vite dev/preview 代理，不进后端契约）：
 * 浏览器禁止脚本覆写 Host/Origin，而后端 TECH §13.1 要求公开表单 Host 命中本站 verified 域名且提交同源。
 * 沙盒通过 X-Public-Site-Host 声明目标已核验域名，代理剥离该自定义头并改写 Host（写请求同步改写同源 Origin）。
 * 生产部署时后台静态站与站点域名统一由网关/BFF 提供同源入口（见 TECH §13.1 部署要求）。
 */
const apiProxy: ProxyOptions = {
  target: apiTarget,
  changeOrigin: false,
  configure: (proxy) => {
    proxy.on('proxyReq', (proxyReq, req) => {
      const raw = req.headers['x-public-site-host']
      if (typeof raw === 'string') {
        const host = raw.trim().toLowerCase()
        if (host.length > 0 && host.length <= 253 && /^[a-z0-9.-]+$/.test(host)) {
          proxyReq.setHeader('host', host)
          // 后端 verify_public_request 同时校验 Origin 与 Referer，须一并处理避免浏览器本机 Referer 造成跨站误判
          proxyReq.removeHeader('referer')
          const method = (req.method || 'GET').toUpperCase()
          if (!['GET', 'HEAD', 'OPTIONS'].includes(method)) {
            proxyReq.setHeader('origin', `http://${host}`)
          }
        }
        proxyReq.removeHeader('x-public-site-host')
      }
    })
  },
}

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  server: {
    host: '0.0.0.0',
    port: 5173,
    proxy: {
      '/api': apiProxy,
    },
  },
  preview: {
    host: '0.0.0.0',
    port: 4173,
    proxy: {
      '/api': apiProxy,
    },
  },
  build: {
    chunkSizeWarningLimit: 1200,
    rollupOptions: {
      output: {
        manualChunks: {
          'element-plus': ['element-plus'],
          'vue-vendor': ['vue', 'vue-router', 'pinia'],
        },
      },
    },
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.spec.ts'],
    setupFiles: ['./src/test/setup.ts'],
    css: false,
    coverage: {
      provider: 'v8',
      include: ['src/lib/**/*.ts', 'src/stores/**/*.ts'],
      exclude: ['src/lib/api.ts', 'src/lib/apiB2.ts', 'src/**/*.spec.ts'],
      reporter: ['text', 'json-summary'],
      thresholds: {
        lines: 80,
        functions: 80,
        statements: 80,
        branches: 80,
      },
    },
  },
})
