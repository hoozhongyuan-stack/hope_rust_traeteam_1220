// Vitest 环境下 #imports / #app 的最小映射（组件测试直接通过 props 与 httpClient 注入，不依赖 Nuxt 运行时）
import { ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

export { useRoute, useRouter }
export function useHead(input: unknown) { return input }
export function useSeoMeta(input: unknown) { return input }

export function useRequestHeaders(names?: string[]): Record<string, string> {
  void names
  return { host: 'a.example.test' }
}

export function useRequestFetch() {
  return async (url: string, init?: RequestInit) => {
    const res = await fetch(url, init)
    const json = await res.json()
    if (!res.ok) {
      const err = new Error(json?.message || res.statusText) as Error & { status?: number; data?: unknown }
      err.status = res.status
      err.data = json
      throw err
    }
    return json
  }
}

export function useRequestEvent() {
  return null
}

export async function useAsyncData<T>(_key: string | (() => string), fn: () => Promise<T>) {
  const data = ref<T | null>(null)
  data.value = await fn()
  return { data, error: ref(null), refresh: async () => { data.value = await fn() } }
}

export function defineNuxtRouteMiddleware(fn: unknown) {
  return fn
}

export function definePageMeta(meta: unknown) {
  void meta
}

export async function navigateTo(target: unknown) {
  return target
}
