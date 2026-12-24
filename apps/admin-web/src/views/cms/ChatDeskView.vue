<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { chatTransitionActions } from '@/lib/b2Logic'
import type { TransitionOption } from '@/lib/b2Logic'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, parseServerTime } from '@/lib/time'
import { ApiClientError } from '@/lib/http'

const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()
const chats = ref<Row[]>([])
const sites = ref<Row[]>([])
const lines = ref<Row[]>([])
const loading = ref(true)
const linesLoading = ref(false)
const chatForbidden = ref(false)
const lineForbidden = ref(false)
const linesError = ref<unknown>(null)
const replyError = ref<unknown>(null)
const truncated = ref(false)

const siteId = ref('')
const stateFilter = ref('')
const selectedChatId = ref('')
const replyDraft = ref('')
const sendingReply = ref(false)

const selectedChat = computed(() => chats.value.find((c) => str(c, 'id') === selectedChatId.value) || null)
const filteredChats = computed(() =>
  chats.value.filter((c) => {
    if (siteId.value && str(c, 'site_id') !== siteId.value) return false
    if (stateFilter.value && str(c, 'state') !== stateFilter.value) return false
    return true
  }),
)

/** 仅本人承接的 human 会话可回复（服务端 ops.rs chat_reply 双重校验） */
const replyGate = computed(() => {
  const c = selectedChat.value
  if (!c) return { ok: false, reason: '请先选择会话' }
  if (str(c, 'state') !== 'human') return { ok: false, reason: `当前会话状态为 ${enumLabel(c.state)}（${str(c, 'state')}），须先接入至 human 人工服务态才可回复` }
  if (str(c, 'owner_id') !== str(session.me, 'employee_id')) return { ok: false, reason: '该会话未由当前登录坐席本人承接（owner_id 非本人），不可代为回复' }
  if (!ctx.canDo('chat.reply')) return { ok: false, reason: '当前账号缺少坐席回复权限入口或已被 403 锁定' }
  return { ok: true, reason: '' }
})

watch(selectedChatId, () => {
  replyDraft.value = ''
  replyError.value = null
  void loadTranscript()
})
watch(siteId, () => {
  selectedChatId.value = ''
})

async function loadAll() {
  loading.value = true
  chatForbidden.value = false
  try {
    const ok = await ctx.guardedLoad('cms-chat', () => listRecords('cms-chat'), (r) => (chats.value = r), () => {
      chatForbidden.value = true
      chats.value = []
    })
    chatForbidden.value = !ok
    await ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r))
    if (filteredChats.value.length && !filteredChats.value.some((c) => str(c, 'id') === selectedChatId.value)) {
      selectedChatId.value = str(filteredChats.value[0], 'id')
    }
  } finally {
    loading.value = false
  }
}

async function loadTranscript() {
  lines.value = []
  truncated.value = false
  lineForbidden.value = false
  linesError.value = null
  const cid = selectedChatId.value
  if (!cid) return
  if (ctx.forbiddenResources.has(`chat-transcript:${cid}`)) {
    lineForbidden.value = true
    return
  }
  linesLoading.value = true
  try {
    const res = await cmsB2Api.chatTranscript(cid)
    // 若期间用户切换了会话，丢弃过期响应不写入当前缓存
    if (selectedChatId.value !== cid) return
    lines.value = res.items
    truncated.value = res.truncated
  } catch (err) {
    if (selectedChatId.value !== cid) return
    linesError.value = err
    lines.value = []
    if (err instanceof ApiClientError && (err.status === 403 || err.status === 404)) {
      lineForbidden.value = true
      ctx.forbiddenResources.add(`chat-transcript:${cid}`)
    }
  } finally {
    if (selectedChatId.value === cid) linesLoading.value = false
  }
}

function waitText(c: Row): string {
  const started = parseServerTime(str(c, 'started_at'))?.getTime()
  if (!started || c.ended_at) return '—'
  const mins = Math.max(0, Math.floor((Date.now() - started) / 60000))
  return `${mins} 分钟`
}

function senderLabel(s: unknown): string {
  if (s === 'visitor' || s === 'user') return '访客'
  if (s === 'employee' || s === 'agent' || s === 'staff' || s === 'human') return '坐席'
  if (s === 'system') return '系统'
  if (s === 'ai' || s === 'bot') return '系统/自动（历史快照）'
  return String(s || '访客')
}

// ---------------- 会话动作（SM0123-1）与回复（API-01-131） ----------------
const chatActOpen = ref(false)
const chatActTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const chatActReason = ref('')
const chatActReceiver = ref('')
const chatActSaving = ref(false)

function startChatAction(opt: TransitionOption) {
  if (!selectedChat.value) return
  chatActTarget.value = { row: selectedChat.value, opt }
  chatActReason.value = opt.reasonDefault
  chatActReceiver.value = opt.needsReceiver ? str(session.me, 'employee_id') : ''
  chatActOpen.value = true
}

async function submitChatAction() {
  if (!chatActTarget.value || !chatActReason.value.trim()) return
  const { row, opt } = chatActTarget.value
  chatActSaving.value = true
  try {
    await ctx.runTransition(opt.ruleId, {
  resource: 'cms-chat',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.chatAction(str(row, 'id'), opt.act, { reason: chatActReason.value.trim(), ...(chatActReceiver.value.trim() ? { receiver_id: chatActReceiver.value.trim() } : {}) }, v),
  onSuccess: async () => {
          chatActOpen.value = false
          const keepId = selectedChatId.value
          await loadAll()
          selectedChatId.value = keepId
          await loadTranscript()
        },
})
  } finally {
    chatActSaving.value = false
  }
}

async function sendReply() {
  replyError.value = null
  const text = replyDraft.value.trim()
  if (!replyGate.value.ok || !text) {
    replyError.value = new Error(!text ? '回复正文不能为空（1~4000 字）' : replyGate.value.reason)
    return
  }
  if (text.length > 4000) {
    replyError.value = new Error('回复正文不能超过 4000 字')
    return
  }
  const cid = selectedChatId.value
  sendingReply.value = true
  try {
    await ctx.runAction('chat.reply', async () => {
      // chat_reply 强制校验 If-Match 为 cms_chat 最新 row_version，且每次回复递增 row_version，故提交前实时重读列表取最新版本
      const freshChats = await listRecords('cms-chat')
      const fresh = freshChats.find((c) => str(c, 'id') === cid)
      const rv = fresh ? Number(fresh.row_version || 1) : Number(selectedChat.value?.row_version || 1)
      return cmsB2Api.chatReply(cid, { body: text }, rv)
    }, {
      throwOnError: true,
      onSuccess: async (res) => {
        replyDraft.value = ''
        ElMessage.success(`回复已发送（seq=${Number(res?.seq || 0)}），会话正文已重新拉取`)
        await loadAll()
        await loadTranscript()
      },
    })
  } catch (err) {
    replyError.value = err
  } finally {
    sendingReply.value = false
  }
}

onMounted(loadAll)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="客服坐席台" ui-code="UI-01-23" description="人工坐席模式（AI 自动应答未启用，B5 顺延）：SM0123-1 转接/接入/结束、本人承接人工回复与授权正文 transcript 已接真实接口" >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 客服坐席台</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新队列</el-button>
        <ActionButton
          v-if="ctx.canDo('lead.create')"
          rule-id="lead.create"
          label="留资登记线索（走真实 API-02-002）"
          test-id="chat-lead-create"
          @click="router.push('/crm/leads?create=1&source=chat')"
        />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09']" />

    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="AI 自动应答未启用（B5 顺延）· 当前不显示任何伪造机器人回复"
      description="坐席仅可对「本人承接的 human 会话」发送人工回复（API-01-131 校验 If-Match 与行锁 seq）；正文优先走 GET /staff/chats/{id}/transcript（过滤 internal 内部备注，越权 403 立即清空缓存并锁定重发）。"
      style="margin-bottom: 12px"
    />

    <div class="desk-grid">
      <!-- 左：会话队列 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">会话队列（{{ filteredChats.length }}）</div>
        <div class="query-bar" style="gap: 8px">
          <el-select v-model="stateFilter" clearable size="small" placeholder="全部状态" style="width: 100%">
            <el-option v-for="s in ['open', 'routing', 'human', 'closed']" :key="s" :label="enumLabel(s)" :value="s" />
          </el-select>
          <SiteSelect v-model="siteId" :sites="sites" placeholder="全部站点" />
        </div>
        <div v-if="chatForbidden" class="field-error-msg">当前账号无官网会话读取权限（403），列表已清空且不再重复请求。</div>
        <div v-else-if="filteredChats.length" class="queue-list" data-test="chat-queue-list">
          <button
            v-for="c in filteredChats"
            :key="str(c, 'id')"
            type="button"
            :class="['queue-item', { active: selectedChatId === str(c, 'id') }]"
            :data-test="`chat-item-${c.id}`"
            @click="selectedChatId = str(c, 'id')"
          >
            <div class="actions-row" style="justify-content: space-between">
              <strong class="mono">{{ str(c, 'visitor_key') ? str(c, 'visitor_key').slice(0, 10) + '…' : str(c, 'id').slice(0, 8) + '…' }}</strong>
              <StatusPill :value="c.state" :label="enumLabel(c.state)" />
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 4px">渠道：{{ c.channel || 'web' }} · 等待/时长：{{ waitText(c) }} · 开始：{{ formatDateTime(str(c, 'started_at')) }}</div>
          </button>
        </div>
        <EmptyBlock v-else description="当前筛选条件下暂无会话记录（可由访客端 API-01-006 创建真实 open 会话）" />
      </div>

      <!-- 中：聊天记录与坐席操作 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">
          <span>会话正文（API-01-140 transcript 授权读取）</span>
          <div class="actions-row">
            <el-tag size="small" effect="plain">已过滤 internal</el-tag>
            <el-button size="small" link :disabled="!selectedChat || lineForbidden" @click="loadTranscript">重读正文</el-button>
          </div>
        </div>

        <template v-if="selectedChat">
          <div class="chat-meta-bar">
            <StatusPill :value="selectedChat.state" :label="enumLabel(selectedChat.state)" />
            <span class="mono muted">会话 ID：{{ selectedChat.id }}</span>
            <span class="muted">坐席 owner：{{ str(selectedChat, 'owner_id') || '未分配' }}</span>
          </div>

          <div v-if="lineForbidden" class="permission-blank" data-test="chat-lines-forbidden">
            <el-empty description="您当前无权查看该会话正文（403 失权不保留预览，本地缓存已立即清空并锁定不再重发）" :image-size="64" />
          </div>
          <div v-else class="msg-scroll" v-loading="linesLoading" data-test="chat-message-list">
            <div v-for="(m, idx) in lines" :key="str(m, 'id')" class="msg-bubble-row" :class="{ self: ['employee', 'agent', 'staff', 'human'].includes(str(m, 'sender')) }">
              <div class="msg-bubble">
                <div class="muted" style="font-size: 11px">#{{ idx + 1 }} · {{ senderLabel(m.sender) }} · {{ formatDateTime(str(m, 'sent_at')) }}</div>
                <div style="margin-top: 4px; white-space: pre-wrap">{{ m.body }}</div>
              </div>
            </div>
            <p v-if="truncated" class="muted" style="font-size: 12px">消息较多，已展示前若干页（可缩小查询范围）。</p>
            <EmptyBlock v-if="!lines.length && !linesLoading" description="该会话暂无可展示的公开/员工消息行" />
          </div>
          <ErrorBanner v-if="linesError && !lineForbidden" :error="linesError" title="会话正文读取失败" @close="linesError = null" />

          <div class="reply-area">
            <ErrorBanner v-if="replyError" :error="replyError" title="回复或会话动作未完成" @close="replyError = null" />
            <el-input
              v-model="replyDraft"
              type="textarea"
              :rows="3"
              :disabled="!replyGate.ok || sendingReply"
              :placeholder="replyGate.ok ? '输入给访客的人工回复（仅本人承接 human 会话可发送；每次发送前重读最新 row_version）' : replyGate.reason"
              maxlength="4000"
              show-word-limit
              data-test="chat-reply-input"
            />
            <div v-if="!replyGate.ok" class="muted" style="font-size: 12px; margin-top: 4px" data-test="chat-reply-disabled-hint">{{ replyGate.reason }}</div>
            <div class="actions-row" style="margin-top: 10px; flex-wrap: wrap">
              <ActionButton
                rule-id="chat.reply"
                label="发送人工回复"
                type="primary"
                :loading="sendingReply"
                :disabled-reason="!replyGate.ok ? replyGate.reason : !replyDraft.trim() ? '请输入回复正文' : ''"
                test-id="chat-send-reply-btn"
                @click="sendReply"
              />
              <template v-for="opt in chatTransitionActions(selectedChat)" :key="opt.act">
                <ActionButton
                  :rule-id="opt.ruleId"
                  :label="opt.label"
                  size="small"
                  :danger="opt.danger"
                  :type="opt.danger ? 'danger' : 'info'"
                  plain
                  :test-id="`chat-act-${opt.act}`"
                  @click="startChatAction(opt)"
                />
              </template>
            </div>
          </div>
        </template>
        <EmptyBlock v-else description="请在左侧选择会话查看详情；未选会话时不展示任何聊天缓存" />
      </div>

      <!-- 右：意向与交接 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">访客意向与 CRM 交接</div>
        <template v-if="selectedChat">
          <el-descriptions :column="1" size="small" border>
            <el-descriptions-item label="访客标识">{{ str(selectedChat, 'visitor_key') || '—' }}</el-descriptions-item>
            <el-descriptions-item label="关联成员">{{ str(selectedChat, 'member_id') || '匿名访客（未登录）' }}</el-descriptions-item>
            <el-descriptions-item label="站点 ID"><span class="mono">{{ str(selectedChat, 'site_id') }}</span></el-descriptions-item>
            <el-descriptions-item label="满意度">{{ selectedChat.rating ?? '未评价' }}</el-descriptions-item>
          </el-descriptions>
          <p class="muted" style="font-size: 12px; margin-top: 12px">
            会话内留资不在回复接口自动建客户；如需建销售线索请通过已落地的线索创建接口（API-02-002，受服务端查重与归属规则约束）。
          </p>
          <ActionButton rule-id="lead.create" label="录入留资线索" plain @click="router.push('/crm/leads?create=1&source=chat')" />
          <ActionButton rule-id="form.create" label="引导访客填本站表单" plain style="margin-top: 8px" @click="router.push('/cms/forms')" />
        </template>
        <p v-else class="muted" style="font-size: 13px">选中会话后展示本站允许的访客上下文信息。</p>
      </div>
    </div>

    <!-- 会话动作确认弹窗 -->
    <el-dialog v-model="chatActOpen" :title="`坐席操作 · ${chatActTarget?.opt.label || ''}`" width="520px" data-test="chat-action-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-alert type="info" :closable="false" show-icon :title="`动作码 ${chatActTarget?.opt.act}`" description="接入会话（a02）为独占承接：若 routing 会话已被其他坐席指定/承接，服务端返回 409 01_081_GUARD。回复与动作完成后自动重读会话队列与正文。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitChatAction">
        <el-form-item v-if="chatActTarget?.opt.needsReceiver" label="指定承接坐席 employee_id（默认本人，可改派其他在职员工 UUID）">
          <el-input v-model="chatActReceiver" class="mono" data-test="chat-receiver-input" />
        </el-form-item>
        <el-form-item label="操作原因（1~500 字）" required>
          <el-input v-model="chatActReason" type="textarea" :rows="3" maxlength="500" data-test="chat-act-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="chatActOpen = false">取消</el-button>
        <el-button type="primary" :loading="chatActSaving" :disabled="!chatActReason.trim()" data-test="submit-chat-act" @click="submitChatAction">确认执行</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.desk-grid {
  display: grid;
  grid-template-columns: 300px minmax(0, 1fr) 280px;
  gap: 14px;
  align-items: start;
}
@media (max-width: 1280px) {
  .desk-grid {
    grid-template-columns: 280px minmax(0, 1fr);
  }
}
@media (max-width: 900px) {
  .desk-grid {
    grid-template-columns: 1fr;
  }
}
.queue-list {
  max-height: 560px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.queue-item {
  text-align: left;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 10px;
  background: #fff;
  cursor: pointer;
}
.queue-item.active {
  border-color: #1553c7;
  background: #eef4ff;
}
.chat-meta-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--color-border);
  font-size: 12px;
}
.msg-scroll {
  min-height: 280px;
  max-height: 440px;
  overflow-y: auto;
  padding: 14px 4px;
}
.msg-bubble-row {
  display: flex;
  margin-bottom: 10px;
}
.msg-bubble-row.self {
  justify-content: flex-end;
}
.msg-bubble {
  max-width: 78%;
  background: #f3f6fb;
  border-radius: 8px;
  padding: 8px 12px;
}
.msg-bubble-row.self .msg-bubble {
  background: #e8f0ff;
}
.reply-area {
  border-top: 1px solid var(--color-border);
  padding-top: 12px;
}
</style>
