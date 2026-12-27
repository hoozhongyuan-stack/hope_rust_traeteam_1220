<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  acceptAiHandoff, claimConversationVia047, closeFeedback049, getAiConversation, getAiMessage,
  getHandoffQueue, getStaffConversationDetail, listAiFeedback, listAiHandoffs, listAiMessages,
  returnConversationToBot, staffReply, type AiRow,
} from '@/lib/apiAi'
import {
  aiStaleVersionCompare, charLength, formatAiDateTime, isUuid, shortId,
  validateReason, validateStaffReplyInput,
} from '@/lib/aiRules'
import { stateLabel } from '@/lib/aiCatalog'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import AiCitationPanel from '@/components/ai/AiCitationPanel.vue'
import AiReasonDialog from '@/components/ai/AiReasonDialog.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const can = (perm: string) => session.can(perm)
const myEmployeeId = computed(() => String(session.me?.employee_id || ''))

// ---------------- 待接管/我的/已结束队列（API-12-091） ----------------
const queueTab = ref<'waiting' | 'mine' | 'closed'>('waiting')
const queueItems = ref<AiRow[]>([])
const queueLoading = ref(false)
const queueError = ref<unknown | null>(null)
const queueHasMore = ref(false)
const queueNextCursor = ref<string | null>(null)
const queueCursor = ref<string | null>(null)
const queueCursorStack = ref<Array<string | null>>([])
const queueLoadedOnce = ref(false)

async function loadQueue(cursor: string | null = null, push = false) {
  queueLoading.value = true
  queueError.value = null
  try {
    const res = await getHandoffQueue(queueTab.value, cursor)
    queueItems.value = res.items
    queueHasMore.value = res.hasMore
    queueNextCursor.value = res.nextCursor
    queueCursor.value = cursor
    if (push) queueCursorStack.value.push(cursor)
    queueLoadedOnce.value = true
  } catch (e) {
    queueError.value = e
  } finally {
    queueLoading.value = false
  }
}

function switchQueueTab(tab: 'waiting' | 'mine' | 'closed') {
  queueTab.value = tab
  queueCursorStack.value = []
  queueCursor.value = null
  void loadQueue(null, false)
}

function queuePrev() {
  const prev = queueCursorStack.value.pop() ?? null
  void loadQueue(prev, false)
}

function queueNext() {
  if (!queueHasMore.value || !queueNextCursor.value) return
  void loadQueue(queueNextCursor.value, true)
}

function handoffIdOf(row: AiRow): string {
  return String(row.handoff_id || row.id || '')
}

// ---------------- 当前选中会话与接管记录 ----------------
const convId = ref('')
const convState = ref('')
const convRowVersion = ref<number | null>(null)
const selectedQueueRow = ref<AiRow | null>(null)
const convLoading = ref(false)
const convError = ref<unknown | null>(null)

const messages = ref<AiRow[]>([]) // 059 原始行：直接渲染 seq/role/body
const messagesLoading = ref(false)
const messagesError = ref<unknown | null>(null)
const messagesLoadedOnce = ref(false)
const messagesTruncated = ref(false)

const handoffs = ref<AiRow[]>([]) // 066 接管记录（当前权限可见部分）
const handoffsLoaded = ref(false)
const feedbacks = ref<AiRow[]>([])
const feedbacksError = ref<unknown | null>(null)

// 本会话内通过 010 成功接入的 handoff 缓存（解决 066 对非管理员的行级过滤与列表延迟）
const acceptedHandoffMap = reactive<Record<string, { handoffId: string; employeeId: string; rowVersion: number }>>({})

const myActiveHandoff = computed<AiRow | null>(() => {
  const cid = convId.value
  if (!cid || !myEmployeeId.value) return null
  for (const h of handoffs.value) {
    if (h.ended_at) continue
    if (!h.accepted_at) continue
    if (String(h.employee_id || '') === myEmployeeId.value) return h
  }
  const cached = acceptedHandoffMap[cid]
  if (cached && cached.employeeId === myEmployeeId.value) {
    return { id: cached.handoffId, handoff_id: cached.handoffId, employee_id: cached.employeeId, accepted_at: '本会话已接入', row_version: cached.rowVersion }
  }
  return null
})

const myActiveHandoffId = computed(() => (myActiveHandoff.value ? String(myActiveHandoff.value.handoff_id || myActiveHandoff.value.id || '') : ''))

const hasBodyContext = computed(() => {
  const nonPurged = messages.value.filter((m) => m.state !== 'purged')
  if (!nonPurged.length) return false
  return nonPurged.every((m) => typeof m.body === 'string')
})

const replyDrafts = reactive<Record<string, string>>({})
const replyDraft = computed({
  get: () => replyDrafts[convId.value] ?? '',
  set: (v: string) => { replyDrafts[convId.value] = v },
})
const replyCharsLeft = computed(() => 4000 - charLength(replyDraft.value))
const replySending = ref(false)
const replyError = ref<unknown | null>(null)
const replyCompareRows = ref<Array<{ field: string; label: string; mine: string; theirs: string }>>([])

const replyGate = computed<{ allowed: boolean; reason: string }>(() => {
  if (!convId.value) return { allowed: false, reason: '请先从左侧队列选择或接入一个会话。' }
  if (!can('api.12.086')) return { allowed: false, reason: '当前账号缺少 api.12.086（坐席发言）权限点，输入框已禁用。' }
  if (convState.value !== 'human') return { allowed: false, reason: `会话当前状态为「${stateLabel('conversation', convState.value)}（${convState.value || '—'}）」，仅人工接管中（human）可发送坐席回复。` }
  if (!myActiveHandoffId.value) return { allowed: false, reason: '该会话尚未由您本人接入：请点击「接入（010）」领取接管后再发言。' }
  if (!messagesLoadedOnce.value) return { allowed: false, reason: '消息上下文尚未加载完成，请稍后或点击「刷新消息（059）」。' }
  if (!hasBodyContext.value) {
    return { allowed: false, reason: '安全门槛（TBD-103）：059 返回的消息中缺少可读 body 正文（或未下发完整上下文），禁止盲答客户，发言输入框已强制禁用。' }
  }
  return { allowed: true, reason: '' }
})

async function refreshConvMeta() {
  const cid = convId.value
  if (!cid) return
  if (can('api.12.076')) {
    try {
      const res = await getAiConversation(cid)
      convState.value = String(res.row.state || convState.value)
      if (res.row.row_version !== undefined) convRowVersion.value = Number(res.row.row_version)
      return
    } catch (e) {
      convError.value = e
    }
  }
  if (can('api.12.032')) {
    try {
      const res = await getStaffConversationDetail(cid)
      convState.value = String(res.row.state || convState.value)
      convRowVersion.value = (res.etagVersion ?? Number(res.row.row_version || 0)) || (convRowVersion.value ?? 0)
    } catch {
      // 非会话本人（坐席接管他人会话）时 032 不可用，沿用 091 队列携带的 conversation_row_version
    }
  }
}

async function loadMessages() {
  const cid = convId.value
  if (!cid) return
  if (!can('api.12.059')) {
    messages.value = []
    messagesError.value = { status: 0, code: 'LOCAL_VALIDATION', message: '当前账号缺少 api.12.059（会话消息记录）权限，无法读取 059 复核消息列表。' }
    return
  }
  messagesLoading.value = true
  messagesError.value = null
  messagesTruncated.value = false
  try {
    const all: AiRow[] = []
    let cursor: string | null = null
    for (let i = 0; i < 10; i += 1) {
      const res = await listAiMessages({ conversation_id: cid, limit: 100, ...(cursor ? { cursor } : {}) })
      all.push(...res.items)
      if (!res.hasMore || !res.nextCursor || res.nextCursor === cursor) {
        cursor = null
        break
      }
      cursor = res.nextCursor
      if (i === 9) messagesTruncated.value = true
    }
    all.sort((a, b) => Number(a.seq || 0) - Number(b.seq || 0) || String(a.id || '').localeCompare(String(b.id || '')))
    messages.value = all
    messagesLoadedOnce.value = true
  } catch (e) {
    messagesError.value = e
  } finally {
    messagesLoading.value = false
  }
}

async function loadHandoffsAndFeedback() {
  const cid = convId.value
  handoffsLoaded.value = false
  if (!cid) return
  if (can('api.12.066')) {
    try {
      const res = await listAiHandoffs({ conversation_id: cid, limit: 100 })
      handoffs.value = res.items
    } catch {
      handoffs.value = []
    }
  } else {
    handoffs.value = []
  }
  handoffsLoaded.value = true

  feedbacksError.value = null
  if (can('api.12.067')) {
    try {
      const res = await listAiFeedback({ conversation_id: cid, limit: 100 })
      feedbacks.value = res.items
    } catch (e) {
      feedbacks.value = []
      feedbacksError.value = e
    }
  } else {
    feedbacks.value = []
  }
}

async function selectConversation(cid: string, qRow?: AiRow | null) {
  const target = String(cid || '').trim()
  if (!isUuid(target)) return
  convId.value = target
  selectedQueueRow.value = qRow || selectedQueueRow.value
  replyError.value = null
  replyCompareRows.value = []
  convError.value = null
  messagesLoadedOnce.value = false
  messages.value = []
  handoffs.value = []
  feedbacks.value = []
  convLoading.value = true

  if (selectedQueueRow.value) {
    const crv = Number(selectedQueueRow.value.conversation_row_version || 0)
    if (Number.isSafeInteger(crv) && crv > 0) convRowVersion.value = crv
  }

  try {
    await Promise.all([refreshConvMeta(), loadMessages(), loadHandoffsAndFeedback()])
  } finally {
    convLoading.value = false
  }
}

async function refreshAllCurrent() {
  if (!convId.value) return
  convLoading.value = true
  try {
    await Promise.all([refreshConvMeta(), loadMessages(), loadHandoffsAndFeedback(), loadQueue(queueCursor.value)])
  } finally {
    convLoading.value = false
  }
}

// ---------------- 接入（010） ----------------
const acceptSavingId = ref('')

async function acceptHandoff(h: { handoffId: string; rowVersion: number; conversationId: string; convVersion?: number }) {
  queueError.value = null
  convError.value = null
  acceptSavingId.value = h.handoffId
  try {
    const res = await acceptAiHandoff(h.handoffId, h.rowVersion)
    // 010 响应含权威 conversation_id（会话已进入 human）；其 row_version 是接管单版本，会话版本须经会话详情/076 重新读取
    const targetCid = String(res.data.conversation_id || h.conversationId || '').trim()
    if (!targetCid) throw new Error('服务端 010 响应缺少会话标识 conversation_id')
    if (myEmployeeId.value) {
      acceptedHandoffMap[targetCid] = {
        handoffId: h.handoffId,
        employeeId: myEmployeeId.value,
        rowVersion: Number(res.data.row_version || h.rowVersion + 1),
      }
    }
    ElMessage.success('已原子领取人工接管（010），已切换至接管会话（human）')
    queueCursorStack.value = []
    await loadQueue(null)
    const matchedRow = queueItems.value.find((r) => String(r.conversation_id || '') === targetCid) || null
    await selectConversation(targetCid, matchedRow)
    await refreshConvMeta()
  } catch (e) {
    convError.value = e
  } finally {
    acceptSavingId.value = ''
  }
}

function acceptFromQueueRow(row: AiRow) {
  void acceptHandoff({
    handoffId: handoffIdOf(row),
    rowVersion: Number(row.row_version || 1),
    conversationId: String(row.conversation_id || ''),
  })
}

const waitingHandoffForCurrent = computed<AiRow | null>(() => {
  if (!convId.value) return null
  const q = queueItems.value.find((r) => String(r.conversation_id) === convId.value && r.progress === 'waiting')
  if (q) return q
  if (selectedQueueRow.value && String(selectedQueueRow.value.conversation_id) === convId.value && selectedQueueRow.value.progress === 'waiting') {
    return selectedQueueRow.value
  }
  const h = handoffs.value.find((r) => !r.ended_at && !r.accepted_at)
  return h || null
})

// ---------------- 原因弹窗（047/048/049） ----------------
const reasonDlg = reactive({
  open: false, title: '', impact: '', label: '确认提交', busy: false,
  error: null as unknown,
  task: null as null | ((reason: string) => Promise<void>),
})

function openReasonTask(opts: { title: string; impact: string; label?: string; task: (reason: string) => Promise<void> }) {
  reasonDlg.title = opts.title
  reasonDlg.impact = opts.impact
  reasonDlg.label = opts.label || '确认提交'
  reasonDlg.task = opts.task
  reasonDlg.error = null
  reasonDlg.open = true
}

async function onReasonConfirm(reason: string) {
  if (!reasonDlg.task) return
  reasonDlg.busy = true
  reasonDlg.error = null
  try {
    await reasonDlg.task(validateReason(reason, { max: 500 }))
    reasonDlg.open = false
  } catch (e) {
    reasonDlg.error = e
  } finally {
    reasonDlg.busy = false
  }
}

function openClaim047() {
  if (!convId.value) return
  const cid = convId.value
  openReasonTask({
    title: '管理员直接接管会话（047）',
    impact: '047 触发状态机 SM1209-1-A01（bot → human）并要求关联有效接管申请记录；日常坐席接入请优先使用上方「接入（010）」。',
    task: async (reason) => {
      await claimConversationVia047(cid, reason, Number(convRowVersion.value || 1))
      ElMessage.success('会话已接管为人工状态')
      await refreshAllCurrent()
    },
  })
}

function openReturnBot048() {
  if (!convId.value) return
  const cid = convId.value
  openReasonTask({
    title: '结束人工接管并交回机器人（048）',
    impact: '触发 SM1209-1-A02（human → bot）；需当前渠道已开启且在投放时段内、版本已发布、智能体启用，否则返回 409 12_048_GUARD 且会话与接管状态保持不变。成功后原坐席 086 发言权限失效。',
    label: '确认交回机器人',
    task: async (reason) => {
      await returnConversationToBot(cid, reason, Number(convRowVersion.value || 1))
      delete acceptedHandoffMap[cid]
      ElMessage.success('会话已交回机器人')
      await refreshAllCurrent()
    },
  })
}

function openCloseFeedback049(fb: AiRow) {
  const fid = String(fb.id || '')
  openReasonTask({
    title: '办结评价复核工单（049）',
    impact: `评价记录 ${shortId(fid)}（rating=${stateLabel('feedbackRating', fb.rating)}）将写入处理结论（reason）并标记为已办结。`,
    task: async (reason) => {
      await closeFeedback049(fid, reason, Number(fb.row_version || 1))
      ElMessage.success('评价复核已办结（049）')
      await loadHandoffsAndFeedback()
    },
  })
}

// ---------------- 坐席发言（086） ----------------
async function sendReply() {
  replyError.value = null
  replyCompareRows.value = []
  if (!replyGate.value.allowed) {
    replyError.value = { status: 0, code: 'LOCAL_VALIDATION', message: replyGate.value.reason }
    return
  }
  let parsed: { handoff_id: string; body: string }
  try {
    parsed = validateStaffReplyInput(myActiveHandoffId.value, replyDraft.value)
  } catch (e) {
    replyError.value = e
    return
  }
  const cid = convId.value
  replySending.value = true
  try {
    await staffReply(cid, parsed.handoff_id, parsed.body, Number(convRowVersion.value || 1))
    replyDrafts[cid] = ''
    ElMessage.success('坐席回复已发送（086，role=staff）')
    await refreshConvMeta()
    await loadMessages()
  } catch (e) {
    // 失败保留回复草稿
    replyError.value = e
    try {
      await refreshConvMeta()
    } catch {
      // 保持原错误
    }
  } finally {
    replySending.value = false
  }
}

// ---------------- 077 消息详情 & 061 引用侧栏 ----------------
const msg077Open = ref(false)
const msg077Loading = ref(false)
const msg077Error = ref<unknown | null>(null)
const msg077Row = ref<AiRow | null>(null)
async function openMessageDetail(row: AiRow) {
  const mid = String(row.id || row.message_id || '')
  if (!isUuid(mid)) return
  msg077Open.value = true
  msg077Loading.value = true
  msg077Error.value = null
  msg077Row.value = null
  try {
    const res = await getAiMessage(mid)
    msg077Row.value = res.row
  } catch (e) {
    msg077Error.value = e
  } finally {
    msg077Loading.value = false
  }
}

const citeDrawer = ref(false)
const citeMessageId = ref<string | null>(null)
const citeInitial = ref<unknown>([])
function openCitations(row: AiRow) {
  citeMessageId.value = String(row.id || row.message_id || '')
  citeInitial.value = Array.isArray(row.citations) ? row.citations : []
  citeDrawer.value = true
}

const deepLinkConvId = ref(String(route.query.conversation_id || route.query.conv || ''))

onMounted(async () => {
  await loadQueue(null)
  if (isUuid(deepLinkConvId.value)) {
    const q = queueItems.value.find((r) => String(r.conversation_id) === deepLinkConvId.value)
    await selectConversation(deepLinkConvId.value, q || null)
  }
})
</script>

<template>
  <div class="page-container review-page" data-test="ui-12-09-page">
    <div class="review-head">
      <div>
        <h1 style="margin: 0; font-size: 24px">人工接管与会话复核</h1>
        <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
          <el-tag size="small" effect="plain">UI-12-09</el-tag>
          API-12-010 / 047 / 048 / 049 / 059 / 061 / 066 / 067 / 076 / 077 / 086 / 091
        </p>
      </div>
      <div>
        <el-button size="small" plain type="primary" data-test="review-go-chat-desk" @click="router.push('/cms/chat-desk')">前往官网坐席台（UI-01-23）↗</el-button>
      </div>
    </div>

    <el-alert type="info" :closable="false" show-icon style="margin-top: 12px" data-test="review-desk-boundary">
      <template #title>台席分工与安全发言门槛</template>
      <div>
        ① 本页为 AI 会话接管、复核质检与纯 AI 接管坐席台；若客户问题已关联官网 <code>cms_chat</code> 会话，请跳转
        <router-link to="/cms/chat-desk">官网客服坐席台（UI-01-23）</router-link> 统一发送，防止同一客户消息从两个入口重复提交。<br>
        ② 坐席发言强制满足三项条件才开放输入：本人已通过 010 有效接入（human 状态）＋ 当前 059 返回完整可读 <code>body</code> 上下文 ＋ 具备 <code>api.12.086</code> 权限。
      </div>
    </el-alert>

    <AiErrorAlert v-if="queueError" :error="queueError" style="margin-top: 10px" @retry="loadQueue(queueCursor)" @close="queueError = null" />

    <div class="review-layout">
      <!-- 左侧队列 -->
      <aside class="review-queue">
        <el-card shadow="never">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>人工接管队列（091）</b>
              <el-button link size="small" :loading="queueLoading" data-test="queue-refresh-btn" @click="loadQueue(queueCursor)">刷新</el-button>
            </div>
          </template>
          <div class="queue-tabs" role="tablist">
            <el-button size="small" :type="queueTab === 'waiting' ? 'primary' : 'default'" data-test="queue-tab-waiting" @click="switchQueueTab('waiting')">待接入</el-button>
            <el-button size="small" :type="queueTab === 'mine' ? 'primary' : 'default'" data-test="queue-tab-mine" @click="switchQueueTab('mine')">我接入中</el-button>
            <el-button size="small" :type="queueTab === 'closed' ? 'primary' : 'default'" data-test="queue-tab-closed" @click="switchQueueTab('closed')">已结束</el-button>
          </div>

          <div v-loading="queueLoading" style="min-height: 200px; margin-top: 10px">
            <el-empty
              v-if="queueLoadedOnce && !queueItems.length"
              :image-size="64"
              :description="queueTab === 'waiting' ? '当前暂无待接入的人工请求' : queueTab === 'mine' ? '您当前没有接入中的会话' : '暂无已结束的接管记录'"
              data-test="queue-empty"
            />
            <ul class="queue-list" data-test="queue-list">
              <li
                v-for="row in queueItems"
                :key="handoffIdOf(row)"
                class="queue-item"
                :class="{ active: String(row.conversation_id) === convId }"
                data-test="queue-item"
                :data-handoff-id="handoffIdOf(row)"
              >
                <div style="display: flex; justify-content: space-between; align-items: center">
                  <el-tag size="small" :type="row.progress === 'waiting' ? 'warning' : row.progress === 'active' ? 'primary' : 'info'">
                    {{ stateLabel('progress', row.progress) }}
                  </el-tag>
                  <small class="mono">等待 {{ Number(row.waiting_seconds || 0) }} 秒</small>
                </div>
                <p class="queue-reason" data-test="queue-reason">{{ row.reason_summary || '（未填写原因摘要）' }}</p>
                <p class="mono queue-sub">会话 {{ shortId(row.conversation_id) }} · {{ formatAiDateTime(row.created_at) }}</p>
                <div class="queue-actions">
                  <el-button size="small" plain data-test="queue-view-btn" @click="selectConversation(String(row.conversation_id), row)">查看会话</el-button>
                  <el-button
                    v-if="row.progress !== 'closed' && can('api.12.010')"
                    size="small"
                    type="primary"
                    :loading="acceptSavingId === handoffIdOf(row)"
                    data-test="queue-accept-btn"
                    @click="acceptFromQueueRow(row)"
                  >接入（010）</el-button>
                </div>
              </li>
            </ul>
          </div>
          <div style="display: flex; justify-content: space-between; margin-top: 10px">
            <el-button size="small" :disabled="!queueCursorStack.length || queueLoading" @click="queuePrev">上一页</el-button>
            <el-button size="small" :disabled="!queueHasMore || queueLoading" data-test="queue-next-btn" @click="queueNext">下一页</el-button>
          </div>

          <el-divider />
          <div style="display: flex; gap: 6px">
            <el-input v-model="deepLinkConvId" size="small" placeholder="按 conversation_id 复核" data-test="review-deep-input" @keyup.enter="selectConversation(deepLinkConvId)" />
            <el-button size="small" type="primary" plain data-test="review-deep-btn" @click="selectConversation(deepLinkConvId)">打开</el-button>
          </div>
        </el-card>
      </aside>

      <!-- 右侧会话详情、059 消息与坐席发言 -->
      <section class="review-main" data-test="review-conv-panel">
        <el-empty v-if="!convId" :image-size="88" description="点击左侧队列中的「查看会话」或「接入（010）」加载 AI 会话记录" />

        <el-card v-else v-loading="convLoading" shadow="never" data-test="review-conv-card">
          <template #header>
            <div class="conv-head">
              <div>
                <b>会话 {{ shortId(convId) }}</b>
                <el-tag style="margin-left: 8px" size="small" :type="convState === 'bot' ? 'primary' : convState === 'human' ? 'warning' : 'info'" data-test="review-conv-state">
                  {{ stateLabel('conversation', convState) }}（{{ convState || '—' }}）
                </el-tag>
              </div>
              <div style="display: flex; flex-wrap: wrap; gap: 6px; align-items: center">
                <span class="mono hint-text">If-Match row_version: {{ convRowVersion ?? '—' }}</span>
                <el-button size="small" :loading="convLoading" data-test="review-refresh-all" @click="refreshAllCurrent">刷新会话与消息</el-button>
                <el-button
                  v-if="can('api.12.010') && waitingHandoffForCurrent && !myActiveHandoffId"
                  size="small"
                  type="primary"
                  :loading="acceptSavingId !== ''"
                  data-test="review-accept-btn"
                  @click="acceptFromQueueRow(waitingHandoffForCurrent)"
                >接入（010）</el-button>
                <el-button v-if="can('api.12.047') && convState === 'bot'" size="small" plain @click="openClaim047">直接接管（047）</el-button>
                <el-button v-if="can('api.12.048') && convState === 'human'" size="small" type="warning" plain data-test="review-return-bot-btn" @click="openReturnBot048">交回机器人（048）</el-button>
              </div>
            </div>
          </template>

          <AiErrorAlert v-if="convError" :error="convError" style="margin-bottom: 10px" @retry="refreshConvMeta" @close="convError = null" />
          <AiErrorAlert
            v-if="replyError"
            :error="replyError"
            style="margin-bottom: 10px"
            :compare-rows="replyCompareRows.length ? replyCompareRows : undefined"
            data-test="review-reply-error"
            @refresh="refreshConvMeta().then(loadMessages)"
            @close="replyError = null"
          />

          <!-- 坐席发言区 -->
          <div class="reply-box" data-test="review-reply-box">
            <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 6px">
              <b>坐席发言（API-12-086）</b>
              <span class="hint-text">当前本人有效接管 ID：<code class="mono" data-test="my-handoff-id">{{ myActiveHandoffId || '（未接入）' }}</code></span>
            </div>
            <el-input
              v-model="replyDraft"
              type="textarea"
              :rows="3"
              maxlength="4000"
              placeholder="接入会话并确认上方 059 消息正文完整可读后再输入对客回复（≤4000 字符）；发生失败或冲突时草稿完整保留。"
              :disabled="!replyGate.allowed || replySending"
              data-test="review-reply-input"
            />
            <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; margin-top: 6px">
              <div>
                <span :class="{ danger: replyCharsLeft < 0 }" class="hint-text">剩余 {{ replyCharsLeft }} 字</span>
                <p v-if="!replyGate.allowed" class="gate-reason" data-test="reply-gate-reason">{{ replyGate.reason }}</p>
              </div>
              <el-button
                type="primary"
                :loading="replySending"
                :disabled="!replyGate.allowed || !replyDraft.trim()"
                data-test="review-send-reply-btn"
                @click="sendReply"
              >发送坐席回复（086）</el-button>
            </div>
          </div>

          <!-- 059 消息列表：直接渲染 seq / role / body -->
          <div class="msg-section">
            <div class="msg-section__head">
              <b>会话消息记录（API-12-059，直接渲染 seq / role / body）</b>
              <el-button size="small" link type="primary" :loading="messagesLoading" data-test="messages-059-refresh" @click="loadMessages">重新拉取（059）</el-button>
            </div>
            <AiErrorAlert v-if="messagesError" :error="messagesError" :show-actions="false" style="margin-bottom: 8px" @close="messagesError = null" />
            <el-alert
              v-if="messagesTruncated"
              type="warning"
              :closable="false"
              title="消息数量超过单页拉取上限，仅展示前 1000 条，可按 message_id 通过 077 单条核验。"
              style="margin-bottom: 8px"
            />
            <el-table :data="messages" border size="small" row-key="id" style="width: 100%" data-test="messages-059-table">
              <el-table-column label="seq" width="80">
                <template #default="{ row }"><span class="mono seq-val" data-test="msg059-seq">{{ row.seq }}</span></template>
              </el-table-column>
              <el-table-column label="role" width="170">
                <template #default="{ row }">
                  <span class="role-val" data-test="msg059-role">{{ row.role }}</span>
                  <el-tag size="small" effect="plain" style="margin-left: 4px">{{ stateLabel('role', row.role) }}</el-tag>
                </template>
              </el-table-column>
              <el-table-column label="body" min-width="300">
                <template #default="{ row }">
                  <div v-if="row.body !== null && row.body !== undefined" class="msg-body body-val" data-test="msg059-body">{{ row.body }}</div>
                  <div v-else class="body-null" data-test="msg059-body-null">（服务端未返回可读 body：未接入/无逐条读权，或已按留存期清理）</div>
                </template>
              </el-table-column>
              <el-table-column label="状态" width="100">
                <template #default="{ row }">{{ stateLabel('message', row.state) }}</template>
              </el-table-column>
              <el-table-column label="操作" width="200" fixed="right">
                <template #default="{ row }">
                  <el-button size="small" link type="primary" data-test="msg-open-077" @click="openMessageDetail(row)">077 详情</el-button>
                  <el-button size="small" link type="primary" data-test="msg-open-citations" @click="openCitations(row)">引用侧栏（061）</el-button>
                </template>
              </el-table-column>
            </el-table>
            <el-empty v-if="messagesLoadedOnce && !messages.length && !messagesError" :image-size="56" description="059 未返回当前账号可见的消息行（非管理员在未接入接管前服务端按行级权限过滤，请先 010 接入或确认权限）" />
          </div>

          <!-- 接管记录（066）与评价复核（067/049） -->
          <div class="sub-grid">
            <el-card v-if="can('api.12.066')" shadow="never">
              <template #header><b>接管记录（066）</b></template>
              <el-table :data="handoffs" size="small" border>
                <el-table-column label="坐席 employee_id" min-width="160">
                  <template #default="{ row }"><span class="mono">{{ row.employee_id || '（待领取）' }}</span></template>
                </el-table-column>
                <el-table-column label="进度" width="90">
                  <template #default="{ row }">{{ stateLabel('progress', row.progress) }}</template>
                </el-table-column>
                <el-table-column label="原因 reason" min-width="160">
                  <template #default="{ row }">{{ row.reason || '—' }}</template>
                </el-table-column>
              </el-table>
            </el-card>

            <el-card v-if="can('api.12.067')" shadow="never" data-test="feedback-review-card">
              <template #header><b>评价反馈与办结（067 / 049）</b></template>
              <AiErrorAlert v-if="feedbacksError" :error="feedbacksError" :show-actions="false" />
              <el-table :data="feedbacks" size="small" border>
                <el-table-column label="评价" width="110">
                  <template #default="{ row }">{{ stateLabel('feedbackRating', row.rating) }}</template>
                </el-table-column>
                <el-table-column label="补充说明" min-width="140">
                  <template #default="{ row }">{{ row.detail || '—' }}</template>
                </el-table-column>
                <el-table-column label="状态" width="90">
                  <template #default="{ row }">{{ stateLabel('feedback', row.state) }}</template>
                </el-table-column>
                <el-table-column label="操作" width="120">
                  <template #default="{ row }">
                    <el-button v-if="row.state === 'open' && can('api.12.049')" size="small" link type="primary" data-test="feedback-close-btn" @click="openCloseFeedback049(row)">办结（049）</el-button>
                    <span v-else class="hint-text">—</span>
                  </template>
                </el-table-column>
              </el-table>
              <el-empty v-if="!feedbacks.length && !feedbacksError" :image-size="48" description="该会话暂无评价反馈记录" />
            </el-card>
          </div>
        </el-card>
      </section>
    </div>

    <!-- 077 单条详情弹窗（直接渲染 seq/role/body） -->
    <el-dialog v-model="msg077Open" title="消息单条详情（API-12-077）" width="680px" append-to-body>
      <AiErrorAlert v-if="msg077Error" :error="msg077Error" :show-actions="false" />
      <div v-loading="msg077Loading">
        <el-descriptions v-if="msg077Row" :column="1" border data-test="msg077-descriptions">
          <el-descriptions-item label="id">{{ msg077Row.id || msg077Row.message_id }}</el-descriptions-item>
          <el-descriptions-item label="seq"><span class="mono" data-test="msg077-seq">{{ msg077Row.seq }}</span></el-descriptions-item>
          <el-descriptions-item label="role"><span data-test="msg077-role">{{ msg077Row.role }}</span>（{{ stateLabel('role', msg077Row.role) }}）</el-descriptions-item>
          <el-descriptions-item label="state">{{ msg077Row.state }}</el-descriptions-item>
          <el-descriptions-item label="body"><pre class="body-pre" data-test="msg077-body">{{ msg077Row.body }}</pre></el-descriptions-item>
        </el-descriptions>
      </div>
    </el-dialog>

    <!-- 061 引用追踪侧栏（按消息展开） -->
    <el-drawer v-model="citeDrawer" title="引用追踪侧栏（按消息展开）" size="480px" append-to-body data-test="citation-drawer">
      <p class="hint-text mono">当前 message_id：{{ citeMessageId }}</p>
      <AiCitationPanel
        v-if="citeMessageId"
        :key="citeMessageId"
        :message-id="citeMessageId"
        :initial-citations="citeInitial"
        :auto-load="true"
      />
    </el-drawer>

    <AiReasonDialog
      v-model="reasonDlg.open"
      :title="reasonDlg.title"
      :impact-note="reasonDlg.impact"
      :confirm-label="reasonDlg.label"
      :loading="reasonDlg.busy"
      :external-error="reasonDlg.error"
      @confirm="onReasonConfirm"
      @clear-error="reasonDlg.error = null"
    />
  </div>
</template>

<style scoped>
.review-head { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: flex-start; gap: 12px; }
.review-layout { display: grid; grid-template-columns: 360px minmax(0, 1fr); gap: 14px; margin-top: 14px; align-items: start; }
.queue-tabs { display: flex; gap: 0; }
.queue-list { list-style: none; margin: 0; padding: 0; }
.queue-item { border: 1px solid var(--el-border-color-lighter); border-radius: 8px; padding: 10px; margin-bottom: 8px; }
.queue-item.active { border-color: var(--el-color-primary); background: var(--el-color-primary-light-9); }
.queue-reason { margin: 6px 0 4px; font-size: 13px; line-height: 1.5; }
.queue-sub { margin: 0 0 8px; color: var(--el-text-color-secondary); font-size: 12px; }
.queue-actions { display: flex; gap: 6px; }
.conv-head { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 10px; align-items: center; }
.reply-box { background: var(--el-fill-color-light); border-radius: 8px; padding: 12px; margin-bottom: 16px; }
.gate-reason { font-size: 12px; color: var(--el-color-warning); margin: 4px 0 0; }
.hint-text { font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0; }
.danger { color: var(--el-color-danger); }
.msg-section { margin-bottom: 16px; }
.msg-section__head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
.msg-body { white-space: pre-wrap; word-break: break-word; line-height: 1.55; }
.body-null { color: var(--el-text-color-placeholder); font-size: 12px; font-style: italic; }
.body-pre { margin: 0; white-space: pre-wrap; word-break: break-word; font-family: inherit; }
.sub-grid { display: flex; flex-direction: column; gap: 12px; }
.mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; }
@media (max-width: 1080px) {
  .review-layout { grid-template-columns: 1fr; }
}
</style>
