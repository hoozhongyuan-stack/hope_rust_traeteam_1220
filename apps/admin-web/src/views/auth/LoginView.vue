<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { Realm } from '@/types/api'
import { useSessionStore } from '@/stores/session'
import { isUuid } from '@/lib/ids'
import { formatCountdown, remainingSeconds } from '@/lib/time'
import { isSafeReturnPath } from '@/lib/validators'
import ErrorBanner from '@/components/ErrorBanner.vue'
import { ApiClientError } from '@/lib/http'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()

const realm = ref<Realm>('staff')
const login = ref('')
const password = ref('')
const siteId = ref('')
const submitting = ref(false)
const loginError = ref<unknown>(null)
const loginFieldErrors = ref<Record<string, string>>({})

const mfaActive = ref(false)
const challengeId = ref('')
const challengeExpires = ref('')
const proof = ref('')
const mfaSubmitting = ref(false)
const mfaError = ref<unknown>(null)
const nowMs = ref(Date.now())
let timer: ReturnType<typeof setInterval> | null = null

const remain = computed(() => remainingSeconds(challengeExpires.value, nowMs.value))
const isThrottledError = computed(
  () => loginError.value instanceof ApiClientError && loginError.value.status === 429,
)

onMounted(() => {
  const qSite = route.query.site_id
  if (typeof qSite === 'string' && isUuid(qSite)) siteId.value = qSite
  timer = setInterval(() => {
    nowMs.value = Date.now()
  }, 1000)
})

onBeforeUnmount(() => {
  if (timer) clearInterval(timer)
})

const bannerAlert = computed(() => {
  const reason = route.query.reason
  if (reason === 'expired') return { type: 'info' as const, title: '会话已失效或已安全退出，请重新登录。' }
  if (reason === 'csrf' || route.query.reauth === '1') {
    return { type: 'info' as const, title: '重新口令验证将刷新当前页面的内存防伪令牌，用于恢复写操作与空间切换。' }
  }
  if (reason === 'site-switch') {
    return { type: 'info' as const, title: '员工跨站点需指定目标站点重新登录；旧会话 Cookie 将在登录成功后被新会话覆盖。' }
  }
  if (reason === 'unavailable') {
    return { type: 'warning' as const, title: '暂时无法连接服务端核验会话状态，请检查网络或稍后重试登录。' }
  }
  if (reason === 'logout-unconfirmed') {
    return {
      type: 'warning' as const,
      title: '本机界面已退出，但服务端会话注销未获确认（可能缺少 CSRF 令牌）。请重新登录后立即点击「安全退出」完成服务端注销。',
    }
  }
  return null
})

function switchRealm(next: Realm) {
  realm.value = next
  resetMfa()
  loginError.value = null
  password.value = ''
}

function resetMfa() {
  mfaActive.value = false
  challengeId.value = ''
  challengeExpires.value = ''
  proof.value = ''
  mfaError.value = null
}

function destinationAfterLogin(currentRealm: Realm): string {
  const safe = isSafeReturnPath(route.query.return_path)
  if (safe && !safe.startsWith('/login') && !safe.startsWith('/activate')) return safe
  return currentRealm === 'customer' ? '/portal/contexts' : '/org/departments'
}

async function submitLogin() {
  loginError.value = null
  loginFieldErrors.value = {}
  password.value = password.value || ''
  if (!login.value.trim()) loginFieldErrors.value.login = '请输入登录账号'
  if (!password.value) loginFieldErrors.value.password = '请输入登录口令'
  if (siteId.value.trim() && !isUuid(siteId.value.trim())) {
    loginFieldErrors.value.siteId = '站点标识须为合法 UUID'
  }
  if (Object.keys(loginFieldErrors.value).length > 0) {
    password.value = ''
    return
  }

  submitting.value = true
  try {
    const result = await session.login(
      realm.value,
      login.value.trim(),
      password.value,
      siteId.value.trim() || null,
    )
    password.value = ''
    if (result.authenticated) {
      await router.replace(destinationAfterLogin(realm.value))
      return
    }
    if (result.challenge_id) {
      challengeId.value = result.challenge_id
      challengeExpires.value = result.expires_at
      mfaActive.value = true
      mfaError.value = null
      nowMs.value = Date.now()
    }
  } catch (err) {
    password.value = ''
    loginError.value = err
  } finally {
    submitting.value = false
  }
}

async function submitMfa() {
  mfaError.value = null
  if (!proof.value.trim()) {
    mfaError.value = new Error('请输入带外收到的验证凭据')
    return
  }
  if (remain.value <= 0) {
    mfaError.value = new Error('验证挑战已超时，请返回重新登录')
    return
  }
  mfaSubmitting.value = true
  try {
    const currentProof = proof.value.trim()
    const result = await session.verifyMfa(challengeId.value, currentProof)
    proof.value = ''
    if (result.authenticated) {
      await router.replace(destinationAfterLogin(realm.value))
    }
  } catch (err) {
    proof.value = ''
    mfaError.value = err
  } finally {
    mfaSubmitting.value = false
  }
}
</script>

<template>
  <main id="main-content" class="auth-page">
    <div class="auth-top">
      <div class="mono" style="color: #54E3ED; letter-spacing: 1px">HOPE RUST · B1 PLATFORM</div>
      <h1>登录经营管理平台</h1>
      <p>员工后台与客户空间身份域分离 · 口令与多因素验证 · 凭据只经安全 Cookie 传递</p>
    </div>

    <div class="auth-card">
      <el-alert
        v-if="bannerAlert"
        :type="bannerAlert.type"
        :title="bannerAlert.title"
        :closable="false"
        show-icon
        style="margin-bottom: 16px"
      />

      <template v-if="!mfaActive">
        <div class="form-group-label">选择登录身份域</div>
        <el-radio-group
          :model-value="realm"
          class="realm-group"
          aria-label="登录身份域"
          @update:model-value="(v: string | number | boolean | undefined) => switchRealm(v === 'customer' ? 'customer' : 'staff')"
        >
          <el-radio-button value="staff">员工登录（PC 后台）</el-radio-button>
          <el-radio-button value="customer">客户登录（本站空间）</el-radio-button>
        </el-radio-group>

        <div class="muted" style="font-size: 12px; margin: 8px 0 16px">
          当前入口：{{ realm === 'staff' ? '员工域（独立任职与角色鉴权，不继承客户身份）' : '客户域（仅可进入获授权客户企业与站点）' }}
        </div>

        <ErrorBanner
          v-if="loginError"
          :error="loginError"
          :title="isThrottledError ? '登录失败锁定提示' : '登录未通过'"
          @close="loginError = null"
        />

        <el-form label-position="top" @submit.prevent="submitLogin">
          <el-form-item label="登录账号（必填）" required>
            <el-input
              v-model="login"
              autocomplete="username"
              maxlength="150"
              placeholder="请输入登录名"
              data-test="login-name"
              :aria-invalid="Boolean(loginFieldErrors.login)"
            />
            <div v-if="loginFieldErrors.login" class="field-error-msg" role="alert">{{ loginFieldErrors.login }}</div>
          </el-form-item>
          <el-form-item label="登录口令（必填）" required>
            <el-input
              v-model="password"
              type="password"
              show-password
              autocomplete="current-password"
              maxlength="256"
              placeholder="请输入口令"
              data-test="login-password"
              :aria-invalid="Boolean(loginFieldErrors.password)"
              @keyup.enter="submitLogin"
            />
            <div v-if="loginFieldErrors.password" class="field-error-msg" role="alert">{{ loginFieldErrors.password }}</div>
          </el-form-item>
          <el-form-item label="目标站点 UUID（可选，通过 X-Site-ID 指定）">
            <el-input
              v-model="siteId"
              class="mono"
              maxlength="36"
              placeholder="留空则使用默认站点；跨站切换时填写目标站点 ID"
              data-test="login-site-id"
              :aria-invalid="Boolean(loginFieldErrors.siteId)"
            />
            <div v-if="loginFieldErrors.siteId" class="field-error-msg" role="alert">{{ loginFieldErrors.siteId }}</div>
          </el-form-item>

          <el-button
            type="primary"
            native-type="submit"
            style="width: 100%; margin-top: 8px"
            :loading="submitting"
            :disabled="submitting"
            data-test="login-submit"
          >
            {{ submitting ? '正在验证…' : '口令登录' }}
          </el-button>
        </el-form>

        <div style="margin-top: 16px; text-align: center">
          <router-link to="/activate" data-test="go-activate">账号激活 / 凭据重设密码</router-link>
          <div class="muted" style="font-size: 12px; margin-top: 6px">
            管理员仅发起开通或重置，一次性凭据经带外投递给本人，由员工自行设置密码。
          </div>
        </div>

        <el-divider content-position="center"><span class="muted" style="font-size: 12px">其他方式</span></el-divider>
        <el-tooltip content="API-09-033 / API-09-034 单点登录未纳入 B1（后端未实现）" placement="top">
          <div>
            <el-button style="width: 100%" disabled>单点登录 SSO / OIDC（B1 未启用）</el-button>
          </div>
        </el-tooltip>
      </template>

      <template v-else>
        <el-steps :active="1" simple style="margin-bottom: 20px; background: #F3F6FB">
          <el-step title="口令验证" />
          <el-step title="多因素验证" />
        </el-steps>

        <el-alert type="success" :closable="false" show-icon style="margin-bottom: 16px">
          <template #title>口令核验通过，验证凭据已带外投递</template>
          <div>
            验证凭据由服务端经带外渠道投递至本人，界面只提供输入与倒计时，不展示凭据内容。
          </div>
        </el-alert>

        <div class="countdown-box" role="timer" aria-live="polite" data-test="mfa-countdown">
          <span>剩余有效时间</span>
          <strong class="mono" :class="{ 'text-danger': remain <= 60 }">{{ formatCountdown(remain) }}</strong>
        </div>

        <div class="muted" style="font-size: 12px; margin-bottom: 6px">挑战编号（challenge_id）</div>
        <div class="mono panel" style="padding: 8px 12px; margin-bottom: 16px; border-radius: 6px">{{ challengeId }}</div>

        <ErrorBanner :error="mfaError" title="二次验证未通过" @close="mfaError = null" />

        <el-alert v-if="remain <= 0" type="error" :closable="false" title="验证挑战已过期，请返回重新发起登录" style="margin-bottom: 12px" />

        <el-form label-position="top" @submit.prevent="submitMfa">
          <el-form-item label="验证凭据（带外投递，必填）" required>
            <el-input
              v-model="proof"
              type="password"
              show-password
              autocomplete="off"
              maxlength="512"
              placeholder="粘贴收到的验证凭据"
              data-test="mfa-proof"
              @keyup.enter="submitMfa"
            />
          </el-form-item>
          <el-button
            type="primary"
            native-type="submit"
            style="width: 100%"
            :loading="mfaSubmitting"
            :disabled="mfaSubmitting || remain <= 0"
            data-test="mfa-submit"
          >
            {{ mfaSubmitting ? '验证中…' : '完成二次验证并登录' }}
          </el-button>
          <el-button style="width: 100%; margin: 12px 0 0" :disabled="mfaSubmitting" data-test="mfa-back" @click="resetMfa">
            返回重新登录
          </el-button>
        </el-form>
      </template>
    </div>

    <div class="muted" style="font-size: 12px; margin-top: 16px; text-align: center; max-width: 460px">
      连续口令失败将触发账号锁定并撤销已签发会话；解锁到期自动恢复登录资格，但不恢复已撤销权限。所有认证请求不写入浏览器本地存储。
    </div>
  </main>
</template>

<style scoped>
.form-group-label {
  font-weight: 600;
  margin-bottom: 8px;
}

.realm-group {
  width: 100%;
  display: flex;
}

.realm-group :deep(.el-radio-button) {
  flex: 1;
}

.realm-group :deep(.el-radio-button__inner) {
  width: 100%;
}

.countdown-box {
  display: flex;
  justify-content: space-between;
  align-items: center;
  background: #EAF1FF;
  color: #164DB1;
  border-radius: 6px;
  padding: 10px 14px;
  margin-bottom: 12px;
}

.countdown-box strong {
  font-size: 20px;
}
</style>
