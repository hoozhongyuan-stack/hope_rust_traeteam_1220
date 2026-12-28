import { defineNuxtConfig } from 'nuxt/config'

// 官网与客户中心入口占位 Nuxt 4 配置（REQ-01-1.1~1.11，UI-01-01~UI-01-12）
// 仅服务端持有 apiBaseUrl；浏览器只访问 Nuxt 同源 BFF，禁止共享缓存登录区。
export default defineNuxtConfig({
  ssr: true,
  telemetry: false,
  devtools: { enabled: false },
  srcDir: 'app/',
  runtimeConfig: {
    apiBaseUrl: process.env.NUXT_API_BASE_URL || 'http://127.0.0.1:19381',
    trustProxy: process.env.NUXT_TRUST_PROXY === 'true',
    public: {
      siteUrl: process.env.NUXT_PUBLIC_SITE_URL || '',
    },
  },
  app: {
    head: {
      htmlAttrs: { lang: 'zh-CN' },
      meta: [
        { charset: 'utf-8' },
        {
          name: 'viewport',
          content: 'width=device-width, initial-scale=1, viewport-fit=cover',
        },
        { name: 'referrer', content: 'strict-origin-when-cross-origin' },
      ],
    },
  },
  css: ['~/assets/css/main.css'],
  routeRules: {
    '/help': {
      headers: {
        'Cache-Control': 'no-store, private, max-age=0',
        Pragma: 'no-cache',
      },
    },
    '/help/**': {
      headers: {
        'Cache-Control': 'no-store, private, max-age=0',
        Pragma: 'no-cache',
      },
    },
    '/ai-assistant': {
      headers: {
        'Cache-Control': 'no-store, private, max-age=0',
        Pragma: 'no-cache',
        'X-Robots-Tag': 'noindex, nofollow, noarchive',
      },
    },
    '/portal/**': {
      headers: {
        'Cache-Control': 'no-store, private, max-age=0',
        Pragma: 'no-cache',
        'X-Robots-Tag': 'noindex, nofollow, noarchive',
      },
    },
    '/api/**': {
      headers: {
        'Cache-Control': 'no-store, private, max-age=0',
      },
    },
  },
  typescript: {
    strict: true,
    typeCheck: false,
  },
  nitro: {
    preset: process.env.NITRO_PRESET || 'node-server',
  },
})
