<script setup lang="ts">
import { computed } from 'vue'
import { useRouter } from 'vue-router'
import { KB_APPROVAL_CENTER_PATH } from '@/lib/knowledgeCatalog'
import { describeKbError, fieldIssueText, compareValueLabel } from '@/lib/knowledgeRules'

const props = withDefaults(defineProps<{
  error: unknown
  context?: { templateDriven?: boolean; spaceKind?: string }
  compareRows?: Array<{ field: string; local: unknown; server: unknown }> | null
  showClose?: boolean
}>(), {
  context: undefined,
  compareRows: null,
  showClose: true,
})

const emit = defineEmits<{
  close: []
  refresh: []
  retry: []
  resetCursor: []
  resetFilter: []
  clearHidden: []
  clearContent: []
  refreshUsage: []
  discard: []
  reauth: []
  goApproval: []
}>()

const router = useRouter()
const view = computed(() => describeKbError(props.error, props.context))

function goApproval() {
  emit('goApproval')
  void Promise.resolve(router.push(KB_APPROVAL_CENTER_PATH)).catch(() => undefined)
}
</script>

<template>
  <el-alert
    class="kb-error-alert"
    :class="`kb-err-${view.actionKind}`"
    :type="view.severity"
    :closable="false"
    show-icon
    data-test="kb-error-alert"
    :data-error-code="view.code"
    :data-action-kind="view.actionKind"
    :data-severity="view.severity"
    style="margin-bottom: 12px"
  >
    <template #title>
      <div style="font-weight: 600" data-test="kb-err-title">{{ view.title }}</div>
    </template>
    <div style="white-space: pre-wrap; line-height: 1.6" data-test="kb-err-hint">{{ view.hint }}</div>
    <ul v-if="view.issues.length" style="margin: 6px 0 0; padding-left: 20px" data-test="kb-err-issues">
      <li v-for="(it, idx) in view.issues" :key="idx" style="font-size: 13px">{{ fieldIssueText(it) }}</li>
    </ul>
    <div v-if="view.requestId" style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px">
      request_id：<span style="font-family: monospace">{{ view.requestId }}</span>
      <span v-if="view.currentRowVersion !== undefined"> · 服务端最新 row_version：{{ view.currentRowVersion }}</span>
    </div>

    <div
      v-if="view.status === 412 || view.code === 'STALE_VERSION'"
      style="margin-top: 8px"
      data-test="kb-412-compare"
    >
      <div style="font-size: 12px; font-weight: 600; margin-bottom: 4px">本地未提交值 vs 服务端最新值对照（确认后才可重提，绝不自动合并覆盖）：</div>
      <table v-if="compareRows && compareRows.length" border="1" cellpadding="4" style="border-collapse: collapse; font-size: 12px; width: 100%">
        <thead><tr><th>字段</th><th>本地待提交值</th><th>服务端最新值（请刷新后核对）</th></tr></thead>
        <tbody>
          <tr v-for="(r, idx) in compareRows" :key="idx">
            <td>{{ r.field }}</td>
            <td style="white-space: pre-wrap">{{ compareValueLabel(r.local) }}</td>
            <td style="white-space: pre-wrap">{{ r.server === undefined ? '待点击「加载服务端最新值」获取' : compareValueLabel(r.server) }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div style="display: flex; flex-wrap: wrap; gap: 8px; margin-top: 8px" @click.stop>
      <el-button
        v-if="view.status === 412 || view.code === 'STALE_VERSION'"
        size="small"
        type="primary"
        plain
        data-test="kb-412-load-latest"
        @click="emit('refresh')"
      >加载服务端最新值（更新本地基准）</el-button>
      <el-button
        v-if="view.status === 412 || view.code === 'STALE_VERSION'"
        size="small"
        text
        data-test="kb-412-discard"
        @click="emit('discard'); emit('close')"
      >放弃本次本地修改</el-button>

      <el-button
        v-if="view.actionKind === 'refresh-version'"
        size="small"
        type="primary"
        plain
        data-test="kb-err-refresh"
        @click="emit('refresh')"
      >重新读取最新详情与版本（不自动重提）</el-button>
      <el-button
        v-if="view.actionKind === 'retry-network'"
        size="small"
        type="primary"
        plain
        data-test="kb-err-retry"
        @click="emit('retry')"
      >沿用原幂等键重试</el-button>
      <el-button
        v-if="view.actionKind === 'reset-cursor'"
        size="small"
        type="primary"
        plain
        data-test="kb-err-reset-cursor"
        @click="emit('resetCursor')"
      >清除游标回到第一页</el-button>
      <el-button
        v-if="view.actionKind === 'reset-filter'"
        size="small"
        type="primary"
        plain
        data-test="kb-err-reset-filter"
        @click="emit('resetFilter')"
      >恢复默认筛选重查</el-button>
      <el-button
        v-if="view.actionKind === 'clear-hidden'"
        size="small"
        type="info"
        plain
        data-test="kb-err-close-hidden"
        @click="emit('clearHidden'); emit('close')"
      >关闭详情并刷新列表第一页</el-button>
      <el-button
        v-if="view.actionKind === 'clear-content'"
        size="small"
        type="info"
        plain
        data-test="kb-err-clear-content"
        @click="emit('clearContent')"
      >返回列表（已清空缓存视图）</el-button>
      <el-button
        v-if="view.actionKind === 'refresh-usage'"
        size="small"
        type="primary"
        plain
        data-test="kb-err-refresh-usage"
        @click="emit('refreshUsage')"
      >刷新阅读凭证（保留反馈草稿）</el-button>
      <el-button
        v-if="view.actionKind === 'reauth'"
        size="small"
        plain
        data-test="kb-err-reauth"
        @click="emit('reauth')"
      >恢复会话 / 重新登录</el-button>
      <el-button
        v-if="view.actionKind === 'go-approval' || view.showApprovalLink"
        size="small"
        type="primary"
        data-test="kb-go-approval"
        @click="goApproval"
      >前往模块 10 审批中心（/approval/tasks）</el-button>
      <el-button
        v-if="showClose && !view.isHiddenInfo && view.actionKind !== 'clear-content'"
        size="small"
        text
        data-test="kb-err-close"
        @click="emit('close')"
      >关闭提示</el-button>
    </div>
  </el-alert>
</template>
