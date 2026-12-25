<script setup lang="ts">
// UI-05-12 服务评价复盘：评价分布（未评价不计满意度）、低分（综合 ≤2）提示主管回访、
// 提交回访（G03 API-05-079，If-Match 取 svc_rating.row_version、幂等键重放核验与 409 05_079_CALLBACK_DONE 如实提示）
import { computed, onMounted, reactive, ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { listSvc, getSvc, getSvcDetails, postRatingCallback } from '@/lib/apiTicket'
import { formatBeijing, validateCallbackInput } from '@/lib/ticketLogic'

const ctx = provideTicketContext(createTicketContext())

const loading = ref(false)
const items = ref<Row[]>([])
const onlyLow = ref(false)
const onlyPending = ref(false)

const callbackDialog = ref(false)
const callbackTarget = ref<Row | null>(null)
const callbackForm = reactive({ callback_at: '', callback_result: '' })
const callbackErrors = ref<string[]>([])
const callbackIdemKey = ref('')

const lastCallback = ref<{ ratingId: string; idemKey: string; body: { callback_at: string; callback_result: string }; rowVersion: number } | null>(null)
const replayStatus = ref<{ ok: boolean; text: string } | null>(null)
const replaying = ref(false)

const detailList = computed(() =>
  items.value
    .map((r) => ({ ...r }))
    .filter((r) => (!onlyLow.value || (r.overall !== undefined && r.overall !== null && Number(r.overall) <= 2)))
    .filter((r) => (!onlyPending.value || !r.callback_at)),
)

const rated = computed(() => items.value.filter((r) => r.overall !== undefined && r.overall !== null && Number(r.overall) >= 1))
const unratedCount = computed(() => items.value.length - rated.value.length)
const avgOverall = computed(() => {
  if (!rated.value.length) return '—'
  const sum = rated.value.reduce((acc, r) => acc + Number(r.overall), 0)
  return (sum / rated.value.length).toFixed(2)
})
const lowCount = computed(() => rated.value.filter((r) => Number(r.overall) <= 2).length)
const pendingCallbackCount = computed(() => items.value.filter((r) => !r.callback_at).length)

function distCount(star: number): number {
  return rated.value.filter((r) => Number(r.overall) === star).length
}

function newKey(): string {
  const suffix = typeof crypto !== 'undefined' && crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}-${Math.random().toString(16).slice(2)}`
  return `cb-review-${suffix}`
}

async function loadReviews() {
  loading.value = true
  items.value = []
  replayStatus.value = null
  await ctx.guardedLoad('svc-rating', async () => {
    const page = await listSvc('svc-rating', { limit: 50 })
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-078')) { byId = (await getSvcDetails('svc-rating', page.items.map((r) => String(r.id)), 6)).byId }
    items.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  })
  loading.value = false
}

function openCallback(row: Row) {
  if (row.callback_at) {
    ctx.lastError.value = {
      status: 409,
      code: '05_079_CALLBACK_DONE',
      title: '该评价已完成回访（本地拦截未发送请求）',
      detail: `回访时间：${formatBeijing(row.callback_at)}。不可重复回访。`,
    }
    return
  }
  callbackTarget.value = { ...row }
  // 后端要求 created_at <= callback_at <= now：取「0.3 秒前」与该评价创建时间的较大者并保留毫秒，避免分秒截断触发 05_079_CALLBACK_TIME
  const createdMs = row.created_at ? new Date(String(row.created_at)).getTime() : 0
  const ts = Number.isFinite(createdMs) ? Math.max(Date.now() - 300, createdMs) : Date.now() - 300
  callbackForm.callback_at = new Date(ts).toISOString()
  callbackForm.callback_result = ''
  callbackErrors.value = []
  callbackIdemKey.value = newKey()
  replayStatus.value = null
  callbackDialog.value = true
}

async function submitCallback() {
  const target = callbackTarget.value
  if (!target) return
  const v = validateCallbackInput(callbackForm)
  callbackErrors.value = v.errors
  if (!v.ok) return
  const body = { callback_at: String(v.body.callback_at), callback_result: String(v.body.callback_result) }
  const idemKey = callbackIdemKey.value
  const rvBefore = Number(target.row_version)
  const res = await ctx.runWrite({
    ruleId: 'ticket.callback',
    label: '登记评价回访',
    row: target,
    localCompare: { callback_at: target.callback_at || null },
    labels: { callback_at: '回访时间' },
    refetch: async () => {
      const fresh = await getSvc('svc-rating', String(target.id))
      items.value = items.value.map((r) => (r.id === fresh.id ? { ...r, ...fresh } : r))
      return fresh
    },
    send: (version) => postRatingCallback(String(target.id), body, version, idemKey),
    onSuccess: async (r) => {
      lastCallback.value = { ratingId: String(target.id), idemKey, body, rowVersion: Number(r.row_version || rvBefore) }
      callbackDialog.value = false
      await loadReviews()
    },
  })
  void res
}

/** 同幂等键重放核验：使用完全相同的 key 与 body 再发一次，服务端返回首响应快照且不重复写入。 */
async function replayLastCallback() {
  const info = lastCallback.value
  if (!info || replaying.value) return
  replaying.value = true
  replayStatus.value = null
  try {
    const fresh = await getSvc('svc-rating', info.ratingId)
    const r = await postRatingCallback(info.ratingId, info.body, info.rowVersion, info.idemKey)
    const rvAfter = Number(r.row_version || 0)
    const dbNow = Number(fresh.row_version || 0)
    const nextStatus = {
      ok: true,
      text: `幂等重放已返回首响应快照（callback=${String(r.callback || 'done')}，返回 row_version=v${rvAfter}，当前库中评价行版本 v${dbNow}）。重放未产生重复回访记录。`,
    }
    await loadReviews()
    // loadReviews 会清空 replayStatus，须在重载完成后再写入，确保重放结果卡片可见
    replayStatus.value = nextStatus
  } catch (err) {
    replayStatus.value = {
      ok: false,
      text: err instanceof Error ? `重放未返回快照：${err.message}（请核对是否有他人已完成新回访或参数不一致）` : '重放失败',
    }
  } finally {
    replaying.value = false
  }
}

onMounted(loadReviews)
</script>

<template>
  <div class="page-wrap" data-test="ticket-reviews-page" data-ui-code="UI-05-12">
    <PageHeader
      title="服务评价复盘"
      ui-code="UI-05-12"
      description="评价分布（未评价不计满意度）、低分（≤2 星）主管回访、回访幂等防重与状态刷新"
      extra-meta="G03 / API-05-059/078/079"
    >
      <template #actions>
        <el-button :loading="loading" data-test="review-refresh-btn" @click="loadReviews">刷新评价</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <div class="review-stat-grid">
      <el-card shadow="never" data-test="review-stat-avg">
        <div class="num">{{ avgOverall }}</div>
        <div class="muted">综合平均分（已评价 {{ rated.length }} 份，未评价 {{ unratedCount }} 份不计入）</div>
      </el-card>
      <el-card shadow="never" data-test="review-stat-low">
        <div class="num low">{{ lowCount }}</div>
        <div class="muted">综合 ≤2 星低分（提示主管回访）</div>
      </el-card>
      <el-card shadow="never" data-test="review-stat-dist">
        <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 6px">
          <el-tag v-for="s in [5, 4, 3, 2, 1]" :key="s" size="small" :type="s <= 2 ? 'danger' : 'info'" :data-test="`review-dist-${s}`">{{ s }} 星：{{ distCount(s) }}</el-tag>
        </div>
        <div class="muted" style="margin-top: 6px">1～5 星分布（未评价不计）</div>
      </el-card>
    </div>

    <el-card shadow="never" v-loading="loading" style="margin-top: 12px">
      <div class="query-bar" style="display: flex; gap: 20px; align-items: center; flex-wrap: wrap; margin-bottom: 10px">
        <el-checkbox v-model="onlyLow" data-test="review-filter-low">只看低分（综合 ≤2）</el-checkbox>
        <el-checkbox v-model="onlyPending" data-test="review-filter-pending">只看待回访</el-checkbox>
        <span class="muted" style="font-size: 12px">待回访总数（当前加载范围）：{{ pendingCallbackCount }}</span>
      </div>
      <el-alert v-if="ctx.resourceErrors['svc-rating']" type="error" :closable="false" show-icon style="margin-bottom: 10px" :title="ctx.resourceErrors['svc-rating'].title" :description="ctx.resourceErrors['svc-rating'].detail" data-test="review-denied" />

      <el-table :data="detailList" size="small" data-test="review-table">
        <el-table-column label="评价 ID" width="120">
          <template #default="{ row }"><span class="mono" style="font-size: 11px">{{ String(row.id).slice(0, 8) }}…</span></template>
        </el-table-column>
        <el-table-column label="态度 / 速度 / 效果 / 综合" min-width="220">
          <template #default="{ row }">
            <span v-if="row.overall !== undefined && row.overall !== null" data-test="review-scores">
              {{ row.attitude ?? '—' }} / {{ row.speed ?? '—' }} / {{ row.outcome ?? '—' }} /
              <b :style="{ color: Number(row.overall) <= 2 ? '#f56c6c' : '#303133' }" :data-test="`review-overall-${row.id}`">{{ row.overall }}</b>
            </span>
            <span v-else class="muted">未返回评分（未评价不计满意度）</span>
          </template>
        </el-table-column>
        <el-table-column label="提示" min-width="150">
          <template #default="{ row }">
            <el-tag v-if="row.overall !== undefined && Number(row.overall) <= 2" type="danger" size="small" data-test="review-low-tag">低分：提示主管回访</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="回访状态" min-width="200">
          <template #default="{ row }">
            <el-tag v-if="row.callback_at" type="success" size="small" :data-test="`review-cb-at-${row.id}`">已回访：{{ formatBeijing(row.callback_at) }}</el-tag>
            <el-tag v-else type="warning" size="small" :data-test="`review-pending-${row.id}`">待回访</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="版本" width="80">
          <template #default="{ row }">v{{ row.row_version }}</template>
        </el-table-column>
        <el-table-column label="操作" width="130" fixed="right">
          <template #default="{ row }">
            <el-button
              v-if="!row.callback_at && ctx.canDo('ticket.callback')"
              size="small"
              type="primary"
              :data-test="`review-open-cb-${row.id}`"
              @click="openCallback(row)"
            >登记回访</el-button>
            <span v-else-if="!ctx.canDo('ticket.callback') && !row.callback_at" class="muted" style="font-size: 12px">无回访权限</span>
            <span v-else class="muted" style="font-size: 12px">—</span>
          </template>
        </el-table-column>
      </el-table>
      <p v-if="!detailList.length && !loading" class="muted" style="text-align: center; padding: 16px" data-test="review-empty">暂无符合条件的评价记录。</p>
    </el-card>

    <el-card v-if="lastCallback" shadow="never" style="margin-top: 12px" data-test="callback-replay-card">
      <template #header><strong>回访幂等核验</strong></template>
      <p style="font-size: 13px; margin-top: 0">
        上一笔回访（评价 {{ lastCallback.ratingId.slice(0, 8) }}…）已使用幂等键 <span class="mono">{{ lastCallback.idemKey }}</span> 提交成功。
        重放同一幂等键与同一请求体会返回首次响应快照，不会重复回访；若改用新参数发起全新回访，服务端将按状态返回 409 05_079_CALLBACK_DONE 拒绝。
      </p>
      <el-button type="primary" plain size="small" :loading="replaying" data-test="callback-replay-btn" @click="replayLastCallback">用原幂等键重放核验</el-button>
      <el-alert v-if="replayStatus" :type="replayStatus.ok ? 'success' : 'warning'" :closable="false" style="margin-top: 10px" :title="replayStatus.text" :data-test="replayStatus.ok ? 'callback-replay-ok' : 'callback-replay-fail'" />
    </el-card>

    <el-dialog v-model="callbackDialog" title="提交回访（API-05-079 · G03）" width="500px" append-to-body data-test="callback-dialog">
      <p class="muted" style="font-size: 12px; margin-top: 0">
        If-Match 取该条评价对象自身 <b>svc_rating.row_version</b>（当前 v{{ callbackTarget?.row_version }}），不使用工单版本；本次幂等键在弹窗期间保持不变，网络超时重试自动去重。
      </p>
      <el-form label-position="top" size="small">
        <el-form-item label="回访时间 callback_at（北京时间）" required>
          <el-input v-model="callbackForm.callback_at" data-test="callback-at-input" />
        </el-form-item>
        <el-form-item label="回访结论 callback_result" required>
          <el-input v-model="callbackForm.callback_result" type="textarea" :rows="4" maxlength="500" show-word-limit placeholder="记录客户反馈、致歉与改进安排（≤500 字，不含凭据）" data-test="callback-result-input" />
        </el-form-item>
      </el-form>
      <el-alert v-if="callbackErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="callback-local-errors">
        <div v-for="(e, i) in callbackErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="callbackDialog = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="callback-submit-btn" @click="submitCallback">提交回访</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.review-stat-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
  gap: 12px;
}
.num {
  font-size: 28px;
  font-weight: 700;
}
.num.low {
  color: #f56c6c;
}
</style>
