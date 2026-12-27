<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { KB_APPROVAL_CENTER_PATH, kbPerm } from '@/lib/knowledgeCatalog'
import {
  canDirectReview,
  canExemptRevision,
  formatKbDateTime,
  kbStateLabel,
  reviewModeOf,
  shortId,
} from '@/lib/knowledgeRules'
import { runKbAction, submitKbRevision } from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import KbErrorAlert from './KbErrorAlert.vue'
import KbConfirmReasonDialog from './KbConfirmReasonDialog.vue'

const props = withDefaults(defineProps<{
  spaceKind: string
  spaceActive: boolean
  spaceReviewTemplateId?: string | null
  revision: Record<string, unknown> | null
}>(), {
  spaceReviewTemplateId: null,
})

const emit = defineEmits<{
  changed: [payload: { action: string; data?: unknown }]
  refresh: []
}>()

const session = useSessionStore()
const router = useRouter()

const rev = computed(() => props.revision)
const state = computed(() => String(rev.value?.state || ''))
const revisionId = computed(() => String(rev.value?.id || ''))
const rowVersion = computed(() => Number(rev.value?.row_version || 0))
const approvalId = computed(() => (rev.value?.approval_id ? String(rev.value.approval_id) : null))

const mode = computed(() => reviewModeOf({ spaceReviewTemplateId: props.spaceReviewTemplateId, approvalId: approvalId.value }))

const error = ref<unknown>(null)
const busy = ref(false)
const lastLocalReason = ref('')
const showSubmitForm = ref(false)
const submitExternal = ref(false)
const submitHumanChecked = ref(false)

const exemptCheck = computed(() => canExemptRevision({
  spaceKind: props.spaceKind,
  external: Boolean(rev.value?.external),
  aiGenerated: Boolean(rev.value?.ai_generated),
  humanChecked: rev.value?.human_checked === undefined ? true : Boolean(rev.value.human_checked),
  spaceReviewTemplateId: props.spaceReviewTemplateId,
  approvalId: approvalId.value,
  hasPermission: session.can(kbPerm(30)),
}))
const exemptEnabled = computed(() => exemptCheck.value.allowed && state.value === 'draft' && props.spaceActive)
const exemptReasonText = computed(() => {
  if (!props.spaceActive) return '空间已停用（active=false），不可执行免审或送审'
  if (state.value !== 'draft' && exemptCheck.value.allowed) return `当前状态为「${kbStateLabel(state.value)}」，仅草稿（draft）可免审入库`
  return exemptCheck.value.reason || '不满足免审条件'
})

const directCheck = computed(() => canDirectReview({
  mode: mode.value,
  state: state.value,
  reviewerAccountId: session.me?.account_id,
  authorId: rev.value?.author_id ? String(rev.value.author_id) : null,
  editorId: rev.value?.editor_id ? String(rev.value.editor_id) : null,
}))

const dialogAction = ref<'approve' | 'return' | 'exempt' | null>(null)
const dialogOpen = computed({
  get: () => dialogAction.value !== null,
  set: (v: boolean) => { if (!v) dialogAction.value = null },
})
const dialogTitle = computed(() => {
  if (dialogAction.value === 'approve') return `核准修订 V${rev.value?.revision ?? ''}（029）`
  if (dialogAction.value === 'return') return `退回修订 V${rev.value?.revision ?? ''}（028）`
  return `免审入库二次确认（030）`
})

function goApproval() {
  void Promise.resolve(router.push(KB_APPROVAL_CENTER_PATH)).catch(() => undefined)
}

function openSubmitForm() {
  submitExternal.value = props.spaceKind !== 'internal' || Boolean(rev.value?.external)
  submitHumanChecked.value = false
  error.value = null
  showSubmitForm.value = true
}

async function doSubmit() {
  if (!submitHumanChecked.value || !props.spaceActive || busy.value) return
  busy.value = true
  error.value = null
  try {
    const res = await submitKbRevision(revisionId.value, { external: submitExternal.value, humanChecked: submitHumanChecked.value }, rowVersion.value)
    showSubmitForm.value = false
    submitHumanChecked.value = false
    emit('changed', { action: 'submit', data: res.data })
  } catch (err) {
    error.value = err
  } finally {
    busy.value = false
  }
}

function openReason(kind: 'approve' | 'return' | 'exempt') {
  error.value = null
  dialogAction.value = kind
}

async function onReasonConfirm(payload: { reason: string; conclusion: string }) {
  if (!dialogAction.value || busy.value) return
  const kind = dialogAction.value
  busy.value = true
  lastLocalReason.value = payload.reason
  error.value = null
  const actionKey = kind === 'approve' ? 'revision.approve' : kind === 'return' ? 'revision.return' : 'revision.exempt'
  try {
    const res = await runKbAction(actionKey, revisionId.value, { reason: payload.reason }, rowVersion.value)
    dialogAction.value = null
    lastLocalReason.value = ''
    emit('changed', { action: kind, data: res.data })
  } catch (err) {
    dialogAction.value = null
    error.value = err
    // 并发下模板绑定/审批实例可能刚写入，通知父页重读空间与修订状态（不自动重放动作）
    emit('refresh')
  } finally {
    busy.value = false
  }
}

function onErrRefresh() {
  error.value = null
  emit('refresh')
}
</script>

<template>
  <section class="kb-review-panel" data-test="kb-review-panel" :data-review-mode="mode" style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 12px 14px; margin-top: 12px">
    <template v-if="rev">
      <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px">
        <div style="font-weight: 700">
          审核与入库 · V{{ rev.revision }}
          <span data-test="kb-review-mode-text" style="font-weight: 500; font-size: 13px; margin-left: 8px; color: var(--el-color-primary)">
            {{ mode === 'template' ? '模式 B：模块 10 模板/流程驱动' : '模式 A：内置审核（非模板）' }}
          </span>
        </div>
        <el-tag size="small" type="info" data-test="kb-review-state">状态：{{ kbStateLabel(state) }}（{{ state }}）</el-tag>
      </div>

      <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 6px; line-height: 1.6">
        <span>版本号 row_version：{{ rev.row_version }}</span> ·
        <span>对外稿 external：{{ String(Boolean(rev.external)) }}</span> ·
        <span>AI 生成 ai_generated：{{ String(Boolean(rev.ai_generated)) }}</span> ·
        <span>作者 account：{{ shortId(rev.author_id) }}</span> ·
        <span>更新时间：{{ formatKbDateTime(rev.updated_at) }}</span>
        <div v-if="approvalId" data-test="kb-approval-id">审批实例 approval_id：<span style="font-family: monospace">{{ approvalId }}</span></div>
      </div>

      <el-alert
        v-if="!spaceActive"
        type="warning"
        :closable="false"
        title="所属空间已停用（active=false），仅可只读查看历史，送审与直接审核已禁用"
        style="margin-top: 8px"
        data-test="kb-review-space-inactive"
      />

      <el-alert
        v-if="mode === 'template'"
        type="info"
        :closable="false"
        title="本修订由模块 10 审批流程驱动（review_template_id 或 approval_id 非空）"
        description="送审后由模块 10 审批流程终态驱动 approved / returned，本页禁用直接核准（029）与退回（028）。请在「审批中心 → 待办审批」办理；若尝试绕过直接审核，服务端会返回 409 11_028/029_GUARD。"
        style="margin-top: 8px"
        data-test="kb-template-review-banner"
      >
        <template #default>
          <div style="font-size: 13px; line-height: 1.6">
            送审后由模块 10 审批流程终态驱动 approved / returned，本页禁用直接核准（029）与退回（028）。请在「审批中心 → 待办审批」办理。
            <div style="margin-top: 6px">
              <el-button size="small" type="primary" data-test="kb-panel-go-approval" @click="goApproval">前往模块 10 审批中心办理</el-button>
            </div>
          </div>
        </template>
      </el-alert>

      <div style="display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-top: 10px">
        <el-button
          v-if="['draft', 'returned'].includes(state) && session.can(kbPerm(8))"
          type="primary"
          size="small"
          :disabled="!spaceActive"
          data-test="kb-open-submit-btn"
          @click="openSubmitForm"
        >送审（008）</el-button>

        <template v-if="mode === 'builtin'">
          <el-button
            v-if="state === 'reviewing' && session.can(kbPerm(29))"
            type="success"
            size="small"
            :disabled="!directCheck.allowed || !spaceActive || busy"
            data-test="kb-approve-direct"
            @click="openReason('approve')"
          >核准修订（029）</el-button>
          <el-button
            v-if="state === 'reviewing' && session.can(kbPerm(28))"
            type="warning"
            size="small"
            :disabled="!directCheck.allowed || !spaceActive || busy"
            data-test="kb-return-direct"
            @click="openReason('return')"
          >退回修订（028）</el-button>
        </template>
        <template v-else>
          <el-button v-if="session.can(kbPerm(29))" size="small" disabled data-test="kb-approve-template-disabled">核准（流程驱动禁用）</el-button>
          <el-button v-if="session.can(kbPerm(28))" size="small" disabled data-test="kb-return-template-disabled">退回（流程驱动禁用）</el-button>
        </template>

        <template v-if="session.can(kbPerm(30))">
          <el-button
            size="small"
            :disabled="!exemptEnabled || busy"
            data-test="kb-exempt-btn"
            @click="openReason('exempt')"
          >免审入库（030）</el-button>
        </template>
      </div>

      <p v-if="session.can(kbPerm(30)) && !exemptEnabled" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin: 6px 0 0" data-test="kb-exempt-disabled-reason">
        免审不可用原因：{{ exemptReasonText }}
      </p>
      <p v-if="mode === 'builtin' && state === 'reviewing' && !directCheck.allowed" style="font-size: 12px; color: var(--el-color-danger); margin: 6px 0 0" data-test="kb-direct-review-disabled-reason">
        {{ directCheck.reason }}
      </p>

      <div v-if="showSubmitForm" style="margin-top: 10px; border: 1px dashed var(--el-border-color); padding: 10px 12px; border-radius: 6px" data-test="kb-submit-form">
        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px">送审预检与确认（008）</div>
        <div><el-checkbox v-model="submitExternal" data-test="kb-submit-external">标记为对外稿（external=true，非内部空间默认勾选）</el-checkbox></div>
        <div style="margin-top: 6px">
          <el-checkbox v-model="submitHumanChecked" data-test="kb-submit-human-check">我已完成人工核对确认（human_checked 必勾{{ rev.ai_generated ? '，本稿为 AI 生成稿' : '' }}）</el-checkbox>
        </div>
        <div v-if="!submitHumanChecked" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin-top: 4px" data-test="kb-submit-check-tip">
          请先勾选「人工核对确认」，未勾选不可提交 008（服务端将对未确认的对外/AI 稿返回 409 11_008_KNOWLEDGE_CHECK）。
        </div>
        <div style="margin-top: 8px; display: flex; gap: 8px">
          <el-button type="primary" size="small" :disabled="!submitHumanChecked || busy || !spaceActive" :loading="busy" data-test="kb-submit-confirm" @click="doSubmit">确认送审（008）</el-button>
          <el-button size="small" text :disabled="busy" @click="showSubmitForm = false">取消</el-button>
        </div>
      </div>

      <p v-if="lastLocalReason" style="font-size: 12px; color: var(--el-text-color-regular); margin: 8px 0 0; background: var(--el-fill-color-light); padding: 6px 8px; border-radius: 4px" data-test="kb-last-local-reason">
        上次未提交的审核意见（已保留，未自动重提）：{{ lastLocalReason }}
      </p>
      <KbErrorAlert
        v-if="error"
        :error="error"
        :context="{ templateDriven: mode === 'template', spaceKind }"
        style="margin-top: 8px"
        @refresh="onErrRefresh"

        @close="error = null"
        @go-approval="goApproval"
      />
    </template>
    <p v-else style="margin: 0; font-size: 13px; color: var(--el-text-color-secondary)">请先在列表中选择一个修订版本查看审核入口。</p>

    <KbConfirmReasonDialog
      v-model="dialogOpen"
      :title="dialogTitle"
      :danger="dialogAction === 'return' || dialogAction === 'exempt'"
      :loading="busy"
      :label="dialogAction === 'exempt' ? '免审依据（reason）' : '审核意见（reason）'"
      :check-label="dialogAction === 'exempt' ? '我已确认该条目属于内部空间、非对外稿且已人工核对，理解免审将直接置为 approved' : undefined"
      :impact-note="dialogAction === 'exempt' ? '030 免审入库仅限启用内部空间且非对外稿，执行后直接置为 approved 并写审核履历（kind=exempt）；公开/客户空间或对外稿服务端将返回 11_030_GUARD。' : undefined"
      :confirm-label="dialogAction === 'approve' ? '确认核准' : dialogAction === 'return' ? '确认退回' : '确认免审入库'"
      @confirm="onReasonConfirm"
    />
  </section>
</template>
