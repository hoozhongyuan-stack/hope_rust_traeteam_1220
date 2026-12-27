import { fileURLToPath } from 'node:url'
import { createRequire } from 'node:module'
import { realpathSync } from 'node:fs'
import path from 'node:path'
import { defineConfig } from 'vitest/config'
import vue from '@vitejs/plugin-vue'

// 将 vue 与其内部 @vue/* 包锁定到同一物理目录下的 ESM 文件，避免 workspace 多版本 CJS/ESM 双实例
const vueRequire = createRequire(new URL('./node_modules/vue/package.json', import.meta.url))
const vueRoot = path.dirname(realpathSync(vueRequire.resolve('vue/package.json')))
const domDir = path.dirname(realpathSync(vueRequire.resolve('@vue/runtime-dom/package.json')))
const domRequire = createRequire(path.join(domDir, 'package.json'))
const coreDir = path.dirname(realpathSync(domRequire.resolve('@vue/runtime-core/package.json')))
const coreRequire = createRequire(path.join(coreDir, 'package.json'))
const reactivityDir = path.dirname(realpathSync(coreRequire.resolve('@vue/reactivity/package.json')))
const reactRequire = createRequire(path.join(reactivityDir, 'package.json'))
const sharedDir = path.dirname(realpathSync(reactRequire.resolve('@vue/shared/package.json')))
const testUtilsDir = path.dirname(realpathSync(vueRequire.resolve('@vue/test-utils/package.json')))

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: {
      vue: path.join(vueRoot, 'dist/vue.runtime.esm-bundler.js'),
      '@vue/runtime-dom': path.join(domDir, 'dist/runtime-dom.esm-bundler.js'),
      '@vue/runtime-core': path.join(coreDir, 'dist/runtime-core.esm-bundler.js'),
      '@vue/reactivity': path.join(reactivityDir, 'dist/reactivity.esm-bundler.js'),
      '@vue/shared': path.join(sharedDir, 'dist/shared.esm-bundler.js'),
      '@vue/test-utils': path.join(testUtilsDir, 'dist/vue-test-utils.esm-bundler.mjs'),
      '~': fileURLToPath(new URL('./app', import.meta.url)),
      '@': fileURLToPath(new URL('./app', import.meta.url)),
      '~~': fileURLToPath(new URL('.', import.meta.url)),
      '#shared': fileURLToPath(new URL('./shared', import.meta.url)),
      '#imports': fileURLToPath(new URL('./tests/helpers/nuxt-stubs.ts', import.meta.url)),
      '#app': fileURLToPath(new URL('./tests/helpers/nuxt-stubs.ts', import.meta.url)),
    },
  },
  test: {
    css: false,
    server: {
      deps: {
        inline: [/@vue\/test-utils/],
      },
    },
    environment: 'jsdom',
    environmentOptions: {
      jsdom: { url: 'https://a.example.test/' },
    },
    include: ['tests/**/*.test.ts'],
    globals: false,
    coverage: {
      provider: 'v8',
      reporter: ['text', 'json-summary'],
      include: [
        'shared/utils/**/*.ts',
        'server/utils/public-core.ts',
        'server/utils/portal-contracts.ts',
        'server/utils/portal-projects.ts',
        'server/utils/knowledge-http.ts',
        'server/utils/knowledge-public.ts',
        'server/utils/ai-bff.ts',
        'server/utils/knowledge-portal.ts',
        'app/components/**/*.vue',
      ],
      thresholds: {
        'shared/utils/**/*.ts': {
          lines: 80,
          statements: 80,
          branches: 80,
          functions: 80,
        },
        'shared/utils/knowledge.ts': {
          lines: 92,
          statements: 92,
          branches: 88,
          functions: 95,
        },
        'server/utils/ai-bff.ts': {
          lines: 85,
          statements: 85,
          branches: 80,
          functions: 90,
        },
        'server/utils/knowledge-*.ts': {
          lines: 88,
          statements: 88,
          branches: 82,
          functions: 90,
        },
        'app/components/knowledge/*.vue': {
          lines: 86,
          statements: 86,
          branches: 80,
          functions: 88,
        },
      },
    },
  },
})
