<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { authApi } from '@/lib/api'
import { isUuid } from '@/lib/ids'
import { ApiClientError, describeApiError } from '@/lib/http'
import { validatePasswordPolicy } from '@/lib/validators'
import ErrorBanner from '@/components/ErrorBanner.vue'

const router = useRouter()

const step = ref(0)
const challengeId = ref('')
const proof = ref('')
const newPassword = ref('')
const confirmPassword = ref('')

const step0Errors = ref<{ challengeId?: string; proof?: string }>({})
const passwordError = ref('')
const confirmError = ref('')
const submitError = ref<unknown>(null)
const invalidCredential = ref(false)
const submitting = ref(false)

const canProceedStep0 = computed(() => challengeId.value.trim() && proof.value.trim())

function toPasswordStep() {
  step0Errors.value = {}
  if (!isUuid(challengeId.value.trim())) {
    step0Errors.value.challengeId = '挑战编号须为合法 UUID（36 位含连字符）'
  }
  if (!proof.value.trim()) {
    step0Errors.value.proof = '请输入带外收到的一次性凭据'
  }
  if (Object.keys(step0Errors.value).length === 0) {
    submitError.value = null
    invalidCredential.value = false
    step.value = 1
  }
}

async function submitNewPassword() {
  passwordError.value = ''
  confirmError.value = ''
  submitError.value = null
  invalidCredential.value = false

  const policy = validatePasswordPolicy(newPassword.value)
  if (!policy.ok) {
    passwordError.value = policy.message || '口令不符合策略'
    newPassword.value = ''
    confirmPassword.value = ''
    return
  }
  if (newPassword.value !== confirmPassword.value) {
    confirmError.value = '两次输入的新密码不一致，请重新输入'
    confirmPassword.value = ''
    return
  }

  submitting.value = true
  try {
    const res = await authApi.completePassword({
      challenge_id: challengeId.value.trim(),
      proof: proof.value.trim(),
      new_password: newPassword.value,
    })
    if (res.completed) {
      newPassword.value = ''
      confirmPassword.value = ''
      proof.value = ''
      step.value = 2
    }
  } catch (err) {
    newPassword.value = ''
    confirmPassword.value = ''
    submitError.value = err
    if (
      err instanceof ApiClientError &&
      (err.code === '09_012_RESET_INVALID' || err.code === '15_000_STATE' || err.code === '09_012_STATE')
    ) {
      invalidCredential.value = true
      proof.value = ''
    } else if (err instanceof ApiClientError && err.code === '09_012_PASSWORD_POLICY') {
      passwordError.value = describeApiError(err)
    } else if (err instanceof ApiClientError && err.code === 'INVALID_FIELD') {
      const issue = err.issues.find((i) => i.field === 'new_password' || i.field === 'proof')
      if (issue?.field === 'new_password') passwordError.value = issue.message
      else invalidCredential.value = true
    }
  } finally {
    submitting.value = false
  }
}

function backToStep0() {
  proof.value = ''
  newPassword.value = ''
  confirmPassword.value = ''
  passwordError.value = ''
  confirmError.value = ''
  submitError.value = null
  invalidCredential.value = false
  step.value = 0
}

function goLogin() {
  void router.push({ path: '/login' })
}
</script>

<template>
  <main id="main-content" class="auth-page">
    <div class="auth-top" style="max-width: 520px">
      <div class="mono" style="color: #54E3ED">UI-09-06 · API-09-012</div>
      <h1>激活与密码重置</h1>
      <p>员工或客户凭带外收到的一次性凭据自行设置密码；完成后旧会话立即失效</p>
    </div>

    <div class="auth-card" style="width: 520px">
      <el-steps :active="step" align-center style="margin-bottom: 24px">
        <el-step title="核验凭据" />
        <el-step title="设置新密码" />
        <el-step title="完成" />
      </el-steps>

      <el-alert type="info" :closable="false" show-icon style="margin-bottom: 20px">
        <template #title>凭据由带外渠道送达本人，管理员不能代设密码</template>
        <div style="font-size: 12px; line-height: 20px; margin-top: 4px">
          B1 后端仅实现一次性凭据激活/重设接口（API-09-012），未实现在线发送验证码接口（API-09-029/030）。请填写管理员发起开通或重置后，通过本地/CI outbox 或正式投递渠道收到的 challenge_id 与 proof。
        </div>
      </el-alert>

      <template v-if="step === 0">
        <el-form label-position="top" @submit.prevent="toPasswordStep">
          <el-form-item label="挑战编号 challenge_id（必填）" required>
            <el-input
              v-model="challengeId"
              class="mono"
              placeholder="粘贴带外通知中的 challenge_id"
              maxlength="64"
              data-test="challenge-id"
            />
            <div v-if="step0Errors.challengeId" class="field-error-msg" role="alert">{{ step0Errors.challengeId }}</div>
          </el-form-item>
          <el-form-item label="一次性凭据 proof（必填）" required>
            <el-input
              v-model="proof"
              type="password"
              show-password
              autocomplete="off"
              placeholder="粘贴带外通知中的 proof（不在界面明文展示）"
              maxlength="512"
              data-test="activate-proof"
            />
            <div v-if="step0Errors.proof" class="field-error-msg" role="alert">{{ step0Errors.proof }}</div>
          </el-form-item>
          <div class="muted" style="font-size: 12px; margin-bottom: 16px">
            说明：下一步仅做本地格式检查，凭据真实性、用途与有效期由服务端在提交新密码时一次性核验。错误次数累计达到 5 次后凭据失效。
          </div>
          <el-button type="primary" style="width: 100%" :disabled="!canProceedStep0" data-test="to-password" @click="toPasswordStep">
            下一步：设置新密码
          </el-button>
        </el-form>
      </template>

      <template v-else-if="step === 1">
        <ErrorBanner v-if="submitError" :error="submitError" title="密码提交未完成" @close="submitError = null" />
        <el-alert
          v-if="invalidCredential"
          type="warning"
          :closable="false"
          title="当前凭据无效或已失效，已清空凭据输入，请返回第一步核对或联系管理员重新发起。"
          style="margin-bottom: 16px"
        />

        <el-form label-position="top" @submit.prevent="submitNewPassword">
          <el-form-item label="新密码（必填）" required>
            <el-input
              v-model="newPassword"
              type="password"
              show-password
              autocomplete="new-password"
              maxlength="256"
              placeholder="8~128 字符，不能全部为同一字符"
              data-test="new-password"
            />
            <div v-if="passwordError" class="field-error-msg" role="alert">{{ passwordError }}</div>
          </el-form-item>
          <el-form-item label="确认新密码（必填）" required>
            <el-input
              v-model="confirmPassword"
              type="password"
              show-password
              autocomplete="new-password"
              maxlength="256"
              placeholder="再次输入新密码"
              data-test="confirm-password"
            />
            <div v-if="confirmError" class="field-error-msg" role="alert">{{ confirmError }}</div>
          </el-form-item>
          <div class="actions-row" style="justify-content: space-between">
            <el-button :disabled="submitting" @click="backToStep0">上一步</el-button>
            <el-button
              type="primary"
              native-type="submit"
              :loading="submitting"
              :disabled="submitting"
              data-test="submit-password"
            >
              {{ submitting ? '提交中…' : '提交并设置新密码' }}
            </el-button>
          </div>
        </el-form>
      </template>

      <template v-else>
        <el-result
          icon="success"
          title="密码设置完成"
          sub-title="一次性凭据已消费，原已签发会话已全部失效。请使用新密码重新登录。"
          data-test="activate-success"
        >
          <template #extra>
            <el-button type="primary" data-test="goto-login" @click="goLogin">前往登录</el-button>
          </template>
        </el-result>
      </template>

      <div style="margin-top: 20px; text-align: center; border-top: 1px solid #DCE3ED; padding-top: 14px">
        <router-link to="/login">返回登录及多因素验证（UI-09-05）</router-link>
      </div>
    </div>
  </main>
</template>
