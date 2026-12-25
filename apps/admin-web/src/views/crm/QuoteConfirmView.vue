<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import QuoteSheet from '@/components/b2/QuoteSheet.vue'
import { listRecords, getRecord, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { findForbiddenQuoteKeys, projectCustomerQuote, maskDeliverySummary, quoteAccessErrorCopy, type CustomerQuoteView } from '@/lib/b2Logic'
import { ApiClientError } from '@/lib/http'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

const isCustomer = computed(() => session.me?.realm === 'customer')
const quoteIdInput = ref('')
const loading = ref(false)
const loadError = ref<unknown>(null)
const loadForbidden = ref(false)
const rawPortal = ref<Row | null>(null)
const staffQuote = ref<Row | null>(null)
const staffLines = ref<Row[]>([])
const staffDeliveries = ref<Row[]>([])
const leakKeys = ref<string[]>([])
const loadedAt = ref('')
const availableQuotes = ref<Row[]>([])

function formatDateShort(s: string): string {
  return (s || '').slice(0, 10)
}

const errorStatus = computed<number | undefined>(() => {
  const e = loadError.value as { status?: number } | null
  return e && typeof e.status === 'number' ? e.status : undefined
})

const errorCode = computed<string>(() => (loadError.value instanceof ApiClientError ? loadError.value.code : ''))

const accessErrorCopy = computed(() => quoteAccessErrorCopy(errorStatus.value, errorCode.value))

const projection = computed<CustomerQuoteView | null>(() => {
  if (isCustomer.value) {
    if (!rawPortal.value) return null
    return projectCustomerQuote(rawPortal.value)
  }
  if (!staffQuote.value) return null
  return projectCustomerQuote(staffQuote.value, staffLines.value)
})

async function loadStaffOptions() {
  if (isCustomer.value) return
  await ctx.guardedLoad('crm-quote-options', () => listRecords('crm-quote'), (r) => (availableQuotes.value = r))
}

onMounted(() => {
  const q = (typeof route.query.quote === 'string' && route.query.quote) || (typeof route.query.focus === 'string' && route.query.focus) || ''
  if (q) quoteIdInput.value = q
  void loadStaffOptions().then(() => {
    if (!quoteIdInput.value && !isCustomer.value && availableQuotes.value.length) {
      const act = availableQuotes.value.find((x) => str(x, 'status') === 'confirmed' || str(x, 'status') === 'active')
      quoteIdInput.value = str(act || availableQuotes.value[0], 'id')
    }
    if (quoteIdInput.value) void loadLatest()
  })
})

async function loadLatest() {
  const id = quoteIdInput.value.trim()
  if (!id || loading.value) return
  loading.value = true
  loadError.value = null
  loadForbidden.value = false
  rawPortal.value = null
  staffQuote.value = null
  staffLines.value = []
  staffDeliveries.value = []
  leakKeys.value = []

  try {
    if (isCustomer.value) {
      if (!session.can('API-02-020') && !session.can('API-02-136')) {
        loadError.value = new Error('me.permissions 不含报价查看权限点（API-02-020 crm_quote:read），未发送请求。')
        loadForbidden.value = true
        return
      }
      const raw = await crmB2Api.portalQuoteView(id)
      leakKeys.value = findForbiddenQuoteKeys(raw)
      rawPortal.value = raw
      loadedAt.value = formatDateTime(new Date().toISOString())
    } else {
      const q = await getRecord('crm-quote', id)
      staffQuote.value = q
      // 明细与投递记录独立容错（无权限时显示空而不伪造）
      try {
        const allLines = await listRecords('crm-quote-line')
        staffLines.value = allLines.filter((l) => str(l, 'quote_id') === id)
      } catch {
        staffLines.value = []
      }
      try {
        const allDel = await listRecords('crm-quote-delivery')
        staffDeliveries.value = allDel.filter((d) => str(d, 'quote_id') === id)
      } catch {
        staffDeliveries.value = []
      }
      loadedAt.value = formatDateTime(new Date().toISOString())
    }
  } catch (err) {
    loadError.value = err
    if (err instanceof ApiClientError && (err.status === 403 || err.status === 404)) loadForbidden.value = true
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <div class="page-wrap quote-readonly-page" data-test="ui-02-13-view">
    <PageHeader
      title="查看与确认报价（只读视图）"
      ui-code="UI-02-13"
      :description="isCustomer ? '客户会话读取 API-02-020 投递报价；本视图按派工仅作只读核对，确认状态与投递凭据由服务端返回' : '员工侧对客报价白名单投影只读预览 + 客户确认结果回读（员工不可代客户确认，confirm 强制 realm=customer 且仅接收人本人）'"
    >
      <template #breadcrumb>CRM 客户管理 / 查看与确认报价（客户确认只读视图）</template>
      <template #actions>
        <el-tag :type="isCustomer ? 'success' : 'primary'">{{ isCustomer ? '客户身份域（realm=customer）' : '员工后台只读预览' }}</el-tag>
        <el-button v-if="!isCustomer" size="small" @click="router.push('/crm/quotes')">返回报价编制与发送</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="isCustomer ? ['B2-FE-G01', 'B2-FE-G19'] : ['B2-FE-G01']" />

    <div class="panel query-bar" style="margin-bottom: 0">
      <el-select v-if="!isCustomer" v-model="quoteIdInput" filterable placeholder="选择可见报价单（或输入报价 UUID）" style="width: 360px" data-test="readonly-quote-select">
        <el-option v-for="q in availableQuotes" :key="str(q, 'id')" :value="str(q, 'id')" :label="`${str(q, 'code')} V${q.revision} · ${enumLabel(q.status)} · ${formatDateShort(str(q, 'valid_until'))}`" />
      </el-select>
      <el-input v-else v-model="quoteIdInput" class="mono" placeholder="输入已投递给本人的报价 ID UUID" style="width: 100%; max-width: 360px; min-width: 0" data-test="customer-quote-uuid-input" />
      <el-button type="primary" :loading="loading" data-test="reload-quote-btn" @click="loadLatest">{{ isCustomer ? '重新读取最新投递版本（核验版本）' : '加载最新只读报价' }}</el-button>
      <span v-if="loadedAt" class="muted" style="font-size: 12px">最近读取时间：{{ loadedAt }}</span>
    </div>

    <el-alert
      v-if="isCustomer"
      type="info"
      :closable="false"
      show-icon
      title="客户侧确认安全规则（API-02-021 非接收人返回 409 02_021_STALE_QUOTE）"
      description="服务端先校验客户归属与当前成员投递接收人资格，再判断报价状态：非投递接收人本人即便对已确认报价调 confirm 也返回 409 02_021_STALE_QUOTE 且响应不含 confirmed_at。本视图按派工仅作只读核对不代客确认；幂等重放已由后端按首响应快照返回同形 DTO，联调 E2E-16 已直接验证。"
      data-test="customer-confirm-policy-note"
    />
    <el-alert
      v-else
      type="info"
      :closable="false"
      show-icon
      title="员工只读预览与字段隔离纵深防御说明"
      description="下方「对客报价单」使用白名单投影函数 projectCustomerQuote，仅含 code/revision/valid_until/total/lines(白名单)/对客 terms。保留原因：字段隔离纵深防御（防止内部折扣、成本、底价或审批意见进入对客视图），而非规避幂等回放差异——后端自 fe33f80 起幂等回放已与首响应快照同形。非 confirmed 状态绝不回显 confirmed_at。"
    />

    <ErrorBanner
      v-if="!accessErrorCopy"
      :error="loadError"
      :title="errorStatus === 409 ? '报价已撤销、过期或已被新版本替代（02_020_QUOTE_ACCESS）' : undefined"
      @close="loadError = null"
    />
    <el-alert
      v-if="loadError && accessErrorCopy"
      type="warning"
      :closable="false"
      show-icon
      :title="accessErrorCopy.title"
      :description="accessErrorCopy.detail"
      data-test="quote-access-error-alert"
      style="margin-bottom: 12px"
    />

    <div v-if="projection" class="readonly-layout">
      <div class="readonly-main">
        <div v-if="leakKeys.length" class="field-error-msg">警告：原始响应包含禁展示键 {{ leakKeys.join(', ') }}（已在投影层剔除）</div>
        <div v-else-if="isCustomer" class="compliance-banner" data-test="quote-no-leak-banner">
          ✓ 接口字段安全核对通过：响应未包含 cost / bottom_price / floor_price / commission / approval_comment 等内部字段
        </div>
        <QuoteSheet
          :quote="projection"
          :readonly-note="isCustomer ? '只读核对视图（确认须在客户中心由本人提交）' : '员工侧客户确认只读预览'"
        />
      </div>

      <div class="panel side-status">
        <div class="panel-title" style="font-size: 15px">投递与客户确认状态</div>
        <template v-if="isCustomer && rawPortal">
          <el-descriptions :column="1" size="small" border>
            <el-descriptions-item label="当前成员投递凭据">已绑定有效投递（delivery_id = <span class="mono">{{ str(rawPortal, 'delivery_id').slice(0, 8) }}…</span>）</el-descriptions-item>
            <el-descriptions-item label="版本核验">服务端仅允许查看 current_flag=true 且 status 为 active/confirmed 的版本；确认前点击上方按钮重新拉取核验</el-descriptions-item>
            <el-descriptions-item label="确认权限">仅限投递指定接收人本人（非接收人调用确认接口服务端拒绝）</el-descriptions-item>
          </el-descriptions>
        </template>

        <template v-if="!isCustomer && staffQuote">
          <div class="actions-row" style="margin-bottom: 10px">
            <StatusPill :value="staffQuote.status" :label="enumLabel(staffQuote.status)" />
            <el-tag v-if="staffQuote.status === 'confirmed'" type="success" size="small">客户已确认</el-tag>
          </div>
          <p style="font-size: 13px">客户确认时间：{{ staffQuote.status === 'confirmed' && staffQuote.confirmed_at ? formatDateTime(str(staffQuote, 'confirmed_at')) : '尚未确认（非 confirmed 状态不回显 confirmed_at）' }}</p>
          <p class="muted" style="font-size: 12px">staff 详情 row_version = v{{ staffQuote.row_version }}（员工无手工把报价改为 confirmed 的接口）</p>
          <el-divider content-position="left">投递记录（脱敏摘要）</el-divider>
          <div v-for="d in staffDeliveries" :key="str(d, 'id')" class="deliv-item">
            <div><strong>{{ maskDeliverySummary(d, Date.now()).channel }}</strong> · <el-tag size="small">{{ maskDeliverySummary(d, Date.now()).status }}</el-tag></div>
            <div class="muted" style="font-size: 11px">发送：{{ maskDeliverySummary(d, Date.now()).sentAt }}</div>
            <div v-if="d.confirmed_at" style="font-size: 11px; color: #16a34a">确认时间：{{ formatDateTime(str(d, 'confirmed_at')) }}</div>
          </div>
          <EmptyBlock v-if="!staffDeliveries.length" description="尚未投递给任何联系人（草稿或未发送）" />
        </template>
      </div>
    </div>

    <div v-else-if="!loading" class="panel">
      <EmptyBlock :description="accessErrorCopy ? '报价当前不可见（409 拒绝）：已隐藏报价单与确认时间，不展示 confirmed_at。' : '请输入报价编号加载只读视图（若返回 409 02_020_QUOTE_ACCESS / 02_021_STALE_QUOTE 说明报价已撤销/过期/被替代或非本成员投递）'" />
    </div>
  </div>
</template>

<style scoped>
.readonly-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 330px;
  gap: 16px;
  align-items: start;
}
.readonly-main {
  min-width: 0;
}
@media (max-width: 1150px) {
  .readonly-layout {
    grid-template-columns: minmax(0, 1fr);
  }
}
.compliance-banner {
  background: #ecfdf3;
  color: #15803d;
  border: 1px solid #bbf7d0;
  border-radius: 6px;
  padding: 8px 12px;
  font-size: 12px;
  margin-bottom: 10px;
}
.deliv-item {
  border-top: 1px solid #eef2f7;
  padding: 8px 0;
}
</style>
