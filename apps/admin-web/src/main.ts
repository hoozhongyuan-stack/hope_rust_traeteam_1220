import { createApp } from 'vue'
import { createPinia } from 'pinia'
import ElementPlus from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import 'element-plus/dist/index.css'
import '@/styles/tokens.css'
import '@/styles/main.css'
import App from './App.vue'
import { createAppRouter } from './router'
import { useSessionStore } from './stores/session'
import { configureHttpSession, type ApiClientError } from './lib/http'

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)

const session = useSessionStore()
const router = createAppRouter()

configureHttpSession({
  getCsrfToken: () => session.csrfToken,
  recoverCsrf: (force?: boolean) => session.recoverCsrf(Boolean(force)),
  onUnauthorized: (_err: ApiClientError) => {
    session.clearLocalSession()
    const current = router.currentRoute.value
    if (!current.meta.public) {
      void router.replace({
        path: '/login',
        query: { return_path: current.fullPath, reason: 'expired' },
      })
    }
  },
  onCsrfFailed: (err: ApiClientError) => {
    session.markCsrfInvalid(err)
  },
})

app.use(router)
app.use(ElementPlus, { locale: zhCn })
app.mount('#app')
