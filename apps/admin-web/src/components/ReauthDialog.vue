<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import ErrorBanner from './ErrorBanner.vue'
import { useSessionStore } from '@/stores/session'
import { authApi } from '@/lib/api'
import { formatCountdown, remainingSeconds } from '@/lib/time'
import { isUuid } from '@/lib/ids'

const session = useSessionStore()

const loginName = ref('')
const password = ref('')
const proof = ref('')
const challengeId = ref('')
const challengeExpires = ref('')
const mfaStep = ref(false)
const submitting = ref(false)
const error = ref<unknown>(null)
const nowMs = ref(Date.now())
let timer: ReturnType<typeof setInterval> | null = null

const visible = computed({
  get: () => session.reauthDialogVisible,
  set: (v) => (session.reauthDialogVisible = v),
})

const remain = computed(() => remainingSeconds(challengeExpires.value, nowMs.value))

function startTimer() {
  if (timer) clearInterval(timer)
  timer = setInterval(() => {
    nowMs.value = Date.now()
  }, 1000)
}

function stopTimer() {
  if (timer) clearInterval(timer)
  timer = null
}

watch(visible, (open) => {
  if (open) {
    password.value = ''
    proof.value = ''
    mfaStep.value = false
    challengeId.value = ''
    challengeExpires.value = ''
    error.value = null
    startTimer()
  } else {
    stopTimer()
  }
})

onBeforeUnmount(stopTimer)

async function submitPassword() {
  error.value = null
  if (!loginName.value.trim() || !password.value) {
    error.value = new Error('请填写登录名与口令')
    return
  }
  submitting.value = true
  try {
    const result = await authApi.login(
      {
        realm: session.me?.realm || 'staff',
        login: loginName.value.trim(),
        password: password.value,
      },
      session.me?.site_id,
    )
    password.value = ''
    if (result.authenticated) {
      await session.completeReauth(result)
      visible.value = false
      ElMessage.success('已完成口令重新验证，防伪令牌已刷新到内存')
      return
    }
    if (result.challenge_id) {
      challengeId.value = result.challenge_id
      challengeExpires.value = result.expires_at
      mfaStep.value = true
      startTimer()
    }
  } catch (err) {
    password.value = ''
    error.value = err
  } finally {
    submitting.value = false
  }
}

async function submitProof() {
  error.value = null
  if (!isUuid(challengeId.value) || !proof.value.trim()) {
    error.value = new Error('请输入带外收到的验证凭据')
    return
  }
  if (remain.value <= 0) {
    error.value = new Error('验证挑战已超时，请返回重新输入口令发起挑战')
    return
  }
  submitting.value = true
  try {
    const currentProof = proof.value.trim()
    proof.value = ''
    const result = await authApi.verifyMfa({ challenge_id: challengeId.value, proof: currentProof })
    if (result.authenticated) {
      await session.completeReauth(result)
      visible.value = false
      ElMessage.success('多因素验证通过，会话与防伪令牌已刷新')
    }
  } catch (err) {
    error.value = err
  } finally {
    submitting.value = false
  }
}

function backToPassword() {
  mfaStep.value = false
  proof.value = ''
  challengeId.value = ''
  error.value = null
}
</script>

<template>
  <el-dialog
    v-model="visible"
    title="重新口令验证以刷新会话防伪值"
    width="480px"
    style="max-width: calc(100vw - 32px)"
    :close-on-click-modal="false"
    append-to-body
  >
    <el-alert
      v-if="session.reauthReason"
      type="info"
      :closable="false"
      :title="session.reauthReason"
      style="margin-bottom: 16px"
    />
    <p class="muted" style="font-size: 12px">
      会话凭据仅通过 HttpOnly Cookie 传输；验证成功后新 Cookie 自动覆盖本机旧 Cookie，防伪值只保存在当前页面内存。
    </p>

    <ErrorBanner :error="error" @close="error = null" />

    <el-form v-if="!mfaStep" label-position="top" @submit.prevent="submitPassword">
      <el-form-item label="登录名" required>
        <el-input v-model="loginName" autocomplete="username" maxlength="150" placeholder="输入当前身份域登录名" data-test="reauth-login" />
      </el-form-item>
      <el-form-item label="登录口令" required>
        <el-input v-model="password" type="password" show-password autocomplete="current-password" maxlength="256" placeholder="输入口令" data-test="reauth-password" @keyup.enter="submitPassword" />
      </el-form-item>
    </el-form>

    <div v-else>
      <el-alert type="success" :closable="false" style="margin-bottom: 12px">
        <template #title>
          验证凭据已通过带外渠道投递，请在 <strong>{{ formatCountdown(remain) }}</strong> 内完成输入
        </template>
      </el-alert>
      <el-form label-position="top" @submit.prevent="submitProof">
        <el-form-item label="验证凭据（带外投递）" required>
          <el-input v-model="proof" autocomplete="one-time-code" maxlength="512" placeholder="输入收到的验证凭据" data-test="reauth-proof" />
        </el-form-item>
      </el-form>
    </div>

    <template #footer>
      <el-button v-if="mfaStep" :disabled="submitting" @click="backToPassword">返回口令步骤</el-button>
      <el-button :disabled="submitting" @click="visible = false">取消</el-button>
      <el-button
        v-if="!mfaStep"
        type="primary"
        :loading="submitting"
        data-test="reauth-submit-password"
        @click="submitPassword"
      >
        验证并刷新会话
      </el-button>
      <el-button
        v-else
        type="primary"
        :loading="submitting"
        :disabled="remain <= 0"
        data-test="reauth-submit-mfa"
        @click="submitProof"
      >
        完成二次验证
      </el-button>
    </template>
  </el-dialog>
</template>
