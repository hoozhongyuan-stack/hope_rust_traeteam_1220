<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, parseServerTime } from '@/lib/time'

const router = useRouter()
const ctx = provideB2Context()
const chats = ref<Row[]>([])
const lines = ref<Row[]>([])
const sites = ref<Row[]>([])
const loading = ref(true)
const chatForbidden = ref(false)
const lineForbidden = ref(false)
const linesError = ref<unknown>(null)

const siteId = ref('')
const stateFilter = ref('')
const selectedChatId = ref('')
const replyDraft = ref('')

const selectedChat = computed(() => chats.value.find((c) => str(c, 'id') === selectedChatId.value) || null)
const filteredChats = computed(() =>
  chats.value.filter((c) => {
    if (siteId.value && str(c, 'site_id') !== siteId.value) return false
    if (stateFilter.value && str(c, 'state') !== stateFilter.value) return false
    return true
  }),
)

const currentLines = computed(() => {
  if (!selectedChatId.value || lineForbidden.value) return []
  return lines.value
    .filter((l) => str(l, 'chat_id') === selectedChatId.value)
    .sort((a, b) => Number(a.seq || 0) - Number(b.seq || 0) || str(a, 'id').localeCompare(str(b, 'id')))
})

const canTakeOverAction = computed(() => selectedChat.value && selectedChat.value.state === 'human' && str(selectedChat.value, 'owner_id'))

watch(selectedChatId, () => {
  replyDraft.value = ''
  void loadLinesForSelected()
})
watch(siteId, () => {
  selectedChatId.value = ''
})

async function loadAll() {
  loading.value = true
  chatForbidden.value = false
  lineForbidden.value = false
  try {
    const ok = await ctx.guardedLoad('cms-chat', () => listRecords('cms-chat'), (r) => (chats.value = r), () => {
      chatForbidden.value = true
      chats.value = []
    })
    chatForbidden.value = !ok
    await ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r))
    if (filteredChats.value.length && !selectedChatId.value) {
      selectedChatId.value = str(filteredChats.value[0], 'id')
    }
  } finally {
    loading.value = false
  }
}

async function loadLinesForSelected() {
  lines.value = []
  lineForbidden.value = false
  linesError.value = null
  if (!selectedChatId.value || ctx.forbiddenResources.has('cms-chat-line')) {
    lineForbidden.value = true
    return
  }
  const ok = await ctx.guardedLoad('cms-chat-line', () => listRecords('cms-chat-line'), (r) => (lines.value = r), (err) => {
    linesError.value = err
    lineForbidden.value = true
    lines.value = []
  })
  if (!ok) {
    lineForbidden.value = true
    lines.value = []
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
  if (s === 'agent' || s === 'staff' || s === 'human') return '坐席'
  if (s === 'ai' || s === 'bot') return '系统/自动（历史快照）'
  return String(s || '访客')
}

onMounted(loadAll)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="客服坐席台" ui-code="UI-01-23" description="当前为人工/留言降级模式（AI 自动应答未启用，模块 12 B5）：展示本站真实会话队列与可读消息；写接口未挂载操作禁用">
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

    <ContractGapAlert :codes="['B2-FE-G08']" />

    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="AI 自动应答未启用（B5 顺延）· 当前不显示任何伪造机器人回复"
      description="匿名咨询先独立留原始记录，不直接创建服务工单（CT-02）；坐席留资不直接把匿名手机号写成已核实客户，请通过「留资登记线索」或公开表单入口按统一查重与归属规则交接 CRM。"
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
        <div v-else-if="filteredChats.length" class="queue-list">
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
        <EmptyBlock v-else description="当前筛选条件下暂无会话记录（cms_chat 通用只读列表为空）" />
      </div>

      <!-- 中：聊天记录 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">
          <span>会话正文（按当前有效权限实时读取）</span>
          <el-tag size="small" effect="plain">只读模式</el-tag>
        </div>

        <template v-if="selectedChat">
          <div class="chat-meta-bar">
            <StatusPill :value="selectedChat.state" :label="enumLabel(selectedChat.state)" />
            <span class="mono muted">会话 ID：{{ selectedChat.id }}</span>
            <span class="muted">坐席 owner：{{ str(selectedChat, 'owner_id') || '未分配' }}</span>
          </div>

          <div v-if="lineForbidden" class="permission-blank" data-test="chat-lines-forbidden">
            <el-empty description="您当前无权查看该会话正文（403 失权来源不保留预览，本地缓存已立即清空）" :image-size="64" />
          </div>
          <div v-else class="msg-scroll" v-loading="loading" data-test="chat-message-list">
            <div v-for="m in currentLines" :key="str(m, 'id')" class="msg-bubble-row" :class="{ self: ['agent', 'staff', 'human'].includes(str(m, 'sender')) }">
              <div class="msg-bubble">
                <div class="muted" style="font-size: 11px">#{{ m.seq }} · {{ senderLabel(m.sender) }} · {{ formatDateTime(str(m, 'sent_at') || str(m, 'created_at')) }}</div>
                <div style="margin-top: 4px; white-space: pre-wrap">{{ m.body || '（附件消息）' }}</div>
              </div>
            </div>
            <EmptyBlock v-if="!currentLines.length" description="该会话暂无可读取的消息行" />
          </div>

          <div class="reply-area">
            <el-input v-model="replyDraft" type="textarea" :rows="3" disabled placeholder="发送人工回复接口 API-01-131（G01）未挂载，输入框保持禁用；接管成功且本人持有会话前同样禁用" />
            <div class="actions-row" style="margin-top: 10px">
              <el-tooltip content="转接 routing 接口 API-01-080 未挂载（B2-FE-G08）" placement="top"><span><el-button size="small" disabled>转接人工（routing）</el-button></span></el-tooltip>
              <el-tooltip content="坐席领取接口未挂载 / API-12-010 属 B5（B2-FE-G08）" placement="top"><span><el-button size="small" disabled>接入会话（human）</el-button></span></el-tooltip>
              <el-button size="small" type="primary" disabled title="G01 回复接口 API-01-131 未挂载（B2-FE-G08）">发送人工回复（接口未开放）</el-button>
              <el-tooltip content="结束会话 API-01-082 未挂载（B2-FE-G08）" placement="top"><span><el-button size="small" type="danger" plain disabled>结束会话</el-button></span></el-tooltip>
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
            坐席侧留资建议通过已落地的线索创建接口（API-02-002，受服务端查重 02_002_MATCH 与归属规则约束）引导录入；会话内留资自动交接通道未在 API-01-131 单列（TBD-17）。
          </p>
          <ActionButton rule-id="lead.create" label="录入留资线索" plain @click="router.push('/crm/leads?create=1&source=chat')" />
          <ActionButton rule-id="form.create" label="引导访客填本站表单" plain style="margin-top: 8px" @click="router.push('/cms/forms')" />
        </template>
        <p v-else class="muted" style="font-size: 13px">选中会话后展示本站允许的访客上下文信息。</p>
      </div>
    </div>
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
  min-height: 320px;
  max-height: 460px;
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
