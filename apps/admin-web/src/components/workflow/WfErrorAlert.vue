<script setup lang="ts">
import { computed } from 'vue'
import { describeWfError, fieldIssueText, objLabel, type FieldDiff } from '@/lib/workflowRules'

const props = defineProps<{
  error: unknown
  context?: string
  /** 412 乐观锁冲突时传入「本地待提交值 vs 服务端最新值」对照行（before=本地待提交，after=服务端最新） */
  compareRows?: FieldDiff[] | null
  /** 412 对照的服务端最新读取说明（如读取时间或来源接口） */
  compareSourceNote?: string
}>()

const emit = defineEmits<{
  close: []
  refresh: []
  retry: []
  resetCursor: []
  resetFilter: []
  restoreFields: []
  goVerify: []
  routeMine: []
  reauth: []
  discard: []
}>()

const view = computed(() => (props.error ? describeWfError(props.error, { resource: props.context }) : null))
const isStaleConflict = computed(() => Boolean(view.value && (view.value.status === 412 || view.value.code === 'STALE_VERSION')))
const isVersionRequired = computed(() => Boolean(view.value && (view.value.status === 428 || view.value.code === 'VERSION_REQUIRED')))

const alertType = computed(() => {
  const v = view.value
  if (!v) return 'info'
  if (v.code === '10_044_HIDDEN') return 'info'
  if (isStaleConflict.value || v.code === '10_050_REMIND_LIMIT') return 'warning'
  if (v.actionKind === 'retry-network' || v.code === '10_011_RESTART_REQUIRED' || v.code === '10_012_PROOF_CONFLICT' || v.code === '10_013_RESULT_UNKNOWN' || v.code === '10_020_GUARD') return 'warning'
  if (v.isLocal) return 'info'
  return 'error'
})

function runPrimary() {
  const kind = view.value?.actionKind
  if (isStaleConflict.value || isVersionRequired.value || kind === 'refresh-version') emit('refresh')
  else if (kind === 'retry-network') emit('retry')
  else if (kind === 'reset-cursor') emit('resetCursor')
  else if (kind === 'reset-filter') emit('resetFilter')
  else if (kind === 'restore-fields') emit('restoreFields')
  else if (kind === 'go-verify') emit('goVerify')
  else if (kind === 'route-mine') emit('routeMine')
  else if (kind === 'clear-hidden') emit('refresh')
  else if (kind === 'reauth') emit('reauth')
  else if (view.value?.isLocal) emit('close')
}

function primaryText(): string {
  if (view.value?.code === '10_044_HIDDEN') return '刷新我的待办（014）并移除当前工作台选中项'
  if (isStaleConflict.value) return '以最新版为基础重新编辑（重读详情，不自动提交）'
  if (isVersionRequired.value) return '重新读取最新详情与版本号（不自动重提）'
  switch (view.value?.actionKind) {
    case 'refresh-version': return '刷新最新版本数据（不自动重提）'
    case 'retry-network': return '沿用原幂等键重试'
    case 'reset-cursor': return '清除游标回到第一页'
    case 'reset-filter': return '恢复默认筛选重查'
    case 'restore-fields': return '还原关键字段为非改值'
    case 'go-verify': return '去核实（转复核人操作）'
    case 'route-mine': return '前往我的申请查看进度'
    case 'clear-hidden': return '关闭并刷新列表'
    case 'reauth': return '恢复 CSRF / 重新验证'
    default: return '知道了'
  }
}

const hasPrimary = computed(() => {
  const k = view.value?.actionKind
  return k !== 'none' || Boolean(view.value?.isLocal) || isStaleConflict.value
})

function hasDiff(row: FieldDiff): boolean {
  return objLabel(row.before) !== objLabel(row.after)
}
</script>

<template>
  <div v-if="view" class="wf-error-box" data-test="wf-error-alert" :data-error-code="view.code">
    <el-alert :type="alertType" :closable="!view.isLocal" show-icon @close="emit('close')">
      <template #title>
        <div class="wf-error-title">
          <strong>{{ isStaleConflict ? `数据已被他人修改（412 STALE_VERSION 版本冲突对照${view.currentRowVersion ? ` · 服务端当前 row_version=${view.currentRowVersion}` : ''}）` : view.title }}</strong>
          <el-tag size="small" type="info" effect="plain" class="ml8">{{ view.code }}</el-tag>
          <el-tag v-if="view.status" size="small" type="info" effect="plain">HTTP {{ view.status }}</el-tag>
        </div>
      </template>
      <div class="wf-error-body">
        <p>{{ view.hint }}</p>

        <!-- 412 本地编辑值 vs 服务端最新可公开值 并列对照卡 -->
        <div v-if="isStaleConflict" class="stale-compare-card" data-test="stale-compare-card">
          <div class="small muted mb6">
            并列对照「本地待提交值」与「服务端最新可公开值」。禁止自动覆盖合并提交；请由您选择以最新版为基础重新编辑或放弃本次修改。
            <span v-if="compareSourceNote">（{{ compareSourceNote }}）</span>
          </div>
          <el-table v-if="compareRows && compareRows.length" :data="compareRows" size="small" border max-height="260" data-test="stale-compare-table">
            <el-table-column prop="field" label="字段" width="170" />
            <el-table-column label="本地待提交值（本地编辑）" min-width="200">
              <template #default="{ row }"><span class="wrap">{{ objLabel(row.before) }}</span></template>
            </el-table-column>
            <el-table-column label="服务端最新值（最新 row_version）" min-width="200">
              <template #default="{ row }">
                <span class="wrap" :class="{ 'diff-text': hasDiff(row) }">{{ objLabel(row.after) }}</span>
              </template>
            </el-table-column>
          </el-table>
          <div v-else class="small muted mb8" data-test="stale-compare-empty">暂未附带字段级对照行<span v-if="view.currentRowVersion">（服务端当前 row_version={{ view.currentRowVersion }}）</span>，请点击下方「以最新版为基础重新编辑」拉取服务端最新详情值对照。</div>
          <div class="wf-error-actions mt6">
            <el-button size="small" type="primary" plain data-test="stale-use-latest" @click="emit('refresh')">以最新版为基础重新编辑</el-button>
            <el-button size="small" data-test="stale-discard" @click="emit('discard'); emit('close')">放弃本次修改</el-button>
          </div>
        </div>

        <ul v-if="view.issues.length > 0" class="wf-issue-list" data-test="wf-error-issues">
          <li v-for="(iss, i) in view.issues" :key="i">{{ fieldIssueText(iss) }}</li>
        </ul>
        <div v-if="view.requestId" class="wf-req-id">请求标识（request_id）：<code>{{ view.requestId }}</code>（仅排障使用，不展示后端堆栈或 SQL）</div>
        <div v-if="!isStaleConflict" class="wf-error-actions">
          <el-button v-if="hasPrimary" size="small" type="primary" plain @click="runPrimary" data-test="wf-error-primary">{{ primaryText() }}</el-button>
          <el-button v-if="view.actionKind !== 'retry-network' && view.actionKind !== 'none' && view.status === 0 && view.code !== 'LOCAL_VALIDATION'" size="small" @click="emit('retry')">沿用原幂等键重试</el-button>
          <el-button size="small" text @click="emit('close')">关闭提示</el-button>
        </div>
        <div v-else class="wf-error-actions">
          <el-button size="small" text @click="emit('close')">关闭提示</el-button>
        </div>
      </div>
    </el-alert>
  </div>
</template>

<style scoped>
.wf-error-box { margin: 8px 0 12px; }
.wf-error-title { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; }
.ml8 { margin-left: 8px; }
.mb6 { margin-bottom: 6px; }
.mt6 { margin-top: 6px; }
.small { font-size: 12px; }
.muted { color: var(--el-text-color-secondary); }
.wrap { word-break: break-all; white-space: normal; }
.diff-text { color: var(--el-color-danger); font-weight: 600; }
.wf-error-body { font-size: 13px; line-height: 1.6; }
.wf-error-body p { margin: 4px 0 8px; white-space: pre-wrap; }
.stale-compare-card { background: rgba(255, 255, 255, 0.85); border: 1px solid var(--el-color-warning-light-5); border-radius: 6px; padding: 10px; margin: 6px 0 10px; }
.wf-issue-list { margin: 4px 0 8px; padding-left: 18px; color: var(--el-color-danger); }
.wf-req-id { color: var(--el-text-color-secondary); font-size: 12px; margin-bottom: 8px; }
.wf-error-actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-top: 6px; }
.wf-error-actions .el-button + .el-button { margin-left: 0; }
</style>
