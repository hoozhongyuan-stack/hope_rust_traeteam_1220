<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import RecordField from '@/components/b2/RecordField.vue'
import ExportCsvDialog from '@/components/b2/ExportCsvDialog.vue'
import { listRecords, getRecord, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { quotePreviewTotals, formatMoney, ratioToPercentText, percentToRatio, isDecimalText, cmpDecimal } from '@/lib/decimal'
import { buildCreateQuoteBody, diffQuoteVersions, maskDeliverySummary, type TransitionOption } from '@/lib/b2Logic'
import { paginate } from '@/lib/collection'
import { QUOTE_CHANNELS } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339, todayInBusinessTz, toLocalInputValue } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const quotes = ref<Row[]>([])
const lines = ref<Row[]>([])
const opps = ref<Row[]>([])
const customers = ref<Row[]>([])
const deliveries = ref<Row[]>([])
const relations = ref<Row[]>([])
const contacts = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const oppFilter = ref(typeof route.query.opportunity === 'string' ? route.query.opportunity : '')
const statusFilter = ref('')
const expiringOnly = ref(route.query.due === 'expiring')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)
const exportOpen = ref(false)

// 编制 / 新建版本抽屉
const editorOpen = ref(false)
const editPrior = ref<Row | null>(null)
const editorScope = ref('')
const editForm = reactive({
  opportunity_id: '',
  valid_until: todayPlusDays(30),
  tax_included: true,
  discount: '0.00',
  lines: [] as Array<{ title: string; unit: string; qty: string; unit_price: string; taxPercent: string; gift: boolean }>,
  terms: { license: '企业私有化授权', delivery: '合同约定范围内远程交付与实施', payment: '按合同约定节点付款', scope: '标准软件功能模块与基础实施服务', note: '' } as Record<string, string>,
})
const editPrecheck = ref('')
const editSaving = ref(false)
const serverQuoteReceipt = ref<Row | null>(null)

// 详情抽屉
const detailOpen = ref(false)
const detailQuote = ref<Row | null>(null)
const diffOtherId = ref('')
const diffRows = ref<ReturnType<typeof diffQuoteVersions>>([])
const diffVisible = ref(false)

// 流转原因弹窗
const quoteActOpen = ref(false)
const quoteActReason = ref('')
const quoteActTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)

// 投递弹窗
const deliverOpen = ref(false)
const deliverForm = reactive({ contact_id: '', channel: 'portal', expireLocal: '' })
const deliverPrecheck = ref('')
const deliverSaving = ref(false)
const deliverReceipt = ref<Row | null>(null)

function todayPlusDays(days: number): string {
  const d = new Date(Date.now() + days * 86_400_000)
  return todayInBusinessTz(d)
}

const filteredQuotes = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return quotes.value.filter((q) => {
    if (oppFilter.value && str(q, 'opportunity_id') !== oppFilter.value) return false
    if (statusFilter.value && str(q, 'status') !== statusFilter.value) return false
    if (expiringOnly.value) {
      if (str(q, 'status') !== 'active' || q.current_flag !== true) return false
      const vu = str(q, 'valid_until')
      if (!vu || vu > todayPlusDays(7) || vu < todayInBusinessTz(new Date())) return false
    }
    if (kw && !`${str(q, 'code')} ${str(q, 'title')} ${str(q, 'code')}`.toLowerCase().includes(kw)) return false
    return true
  }).sort((a, b) => str(b, 'created_at').localeCompare(str(a, 'created_at')))
})

const paged = computed(() => paginate(filteredQuotes.value, page.value, pageSize.value))

const editorCustomerId = computed(() => {
  const o = opps.value.find((x) => str(x, 'id') === editForm.opportunity_id)
  return o ? str(o, 'customer_id') : ''
})

const previewTotals = computed(() =>
  quotePreviewTotals(
    editForm.lines.map((l) => ({
      qty: l.qty,
      unit_price: l.gift ? '0.00' : l.unit_price,
      tax_rate: safePercentRatio(l.taxPercent),
    })),
    editForm.discount,
    editForm.tax_included,
  ),
)

const detailLines = computed(() => {
  if (!detailQuote.value) return []
  const qid = str(detailQuote.value, 'id')
  return lines.value
    .filter((l) => str(l, 'quote_id') === qid)
    .sort((a, b) => Number(a.line_no || 0) - Number(b.line_no || 0))
})

const detailDeliveries = computed(() => {
  if (!detailQuote.value) return []
  const qid = str(detailQuote.value, 'id')
  return deliveries.value.filter((d) => str(d, 'quote_id') === qid)
})

const detailDeliveryBlockReason = computed(() => {
  const q = detailQuote.value
  if (!q) return '未选择报价'
  if (str(q, 'status') !== 'active') return `报价状态为 ${enumLabel(q.status)}，非 active（仅当前有效报价可发送）`
  if (q.current_flag !== true) return '非当前有效版本（current_flag=false，已被更新版本替代）'
  if (str(q, 'valid_until').slice(0, 10) < todayInBusinessTz(new Date())) return '报价已超过有效期 valid_until'
  return ''
})

const recipientOptions = computed(() => {
  const cid = detailQuote.value ? str(detailQuote.value, 'customer_id') : ''
  const rels = relations.value.filter((r) => !cid || str(r, 'customer_id') === cid)
  return rels.map((r) => {
    const c = contacts.value.find((x) => str(x, 'id') === str(r, 'contact_id'))
    return { id: str(r, 'contact_id'), label: `${str(c, 'name') || '联系人'}（${str(r, 'contact_id').slice(0, 8)}…）${r.main_flag ? ' · 主联系人' : ''}` }
  })
})

const sameOppOtherQuotes = computed(() => {
  if (!detailQuote.value) return []
  const oppId = str(detailQuote.value, 'opportunity_id')
  return quotes.value.filter((q) => str(q, 'opportunity_id') === oppId && str(q, 'id') !== str(detailQuote.value, 'id'))
})

function safePercentRatio(pct: string): string {
  try {
    return percentToRatio(pct)
  } catch {
    return '0'
  }
}

watch(oppFilter, () => {
  page.value = 1
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-quote', () => listRecords('crm-quote'), (r) => (quotes.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-quote-line', () => listRecords('crm-quote-line'), (r) => (lines.value = r)),
      ctx.guardedLoad('crm-opportunity', () => listRecords('crm-opportunity'), (r) => (opps.value = r)),
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('crm-quote-delivery', () => listRecords('crm-quote-delivery'), (r) => (deliveries.value = r)),
      ctx.guardedLoad('crm-customer-contact', () => listRecords('crm-customer-contact'), (r) => (relations.value = r)),
      ctx.guardedLoad('crm-contact', () => listRecords('crm-contact'), (r) => (contacts.value = r)),
    ])
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = quotes.value.find((q) => str(q, 'id') === focus)
      if (found) openDetail(found)
    }
  })
})

function blankLine() {
  return { title: '', unit: '套', qty: '1', unit_price: '0.00', taxPercent: '13', gift: false }
}

function openCreate(opportunityId = '') {
  editPrior.value = null
  const oid = opportunityId || oppFilter.value || str(opps.value[0] || {}, 'id')
  Object.assign(editForm, {
    opportunity_id: oid,
    valid_until: todayPlusDays(30),
    tax_included: true,
    discount: '0.00',
    lines: [blankLine()],
    terms: { license: '企业私有化授权', delivery: '合同约定范围内远程交付与实施', payment: '按合同约定节点付款', scope: '标准软件功能模块与基础实施服务', note: '' },
  })
  editorOpen.value = true
  resetEditorScope()
}

function resetEditorScope() {
  editorScope.value = `quote.create.session:${crypto.randomUUID()}`
  editPrecheck.value = ''
  serverQuoteReceipt.value = null
}

function openFromPrior(prior: Row) {
  editPrior.value = prior
  const ql = lines.value
    .filter((l) => str(l, 'quote_id') === str(prior, 'id'))
    .sort((a, b) => Number(a.line_no || 0) - Number(b.line_no || 0))
  Object.assign(editForm, {
    opportunity_id: str(prior, 'opportunity_id'),
    valid_until: str(prior, 'valid_until') >= todayInBusinessTz(new Date()) ? str(prior, 'valid_until') : todayPlusDays(30),
    tax_included: Boolean(prior.tax_included),
    discount: typeof prior.discount === 'string' && !prior.discount.includes('*') ? prior.discount : '0.00',
    lines: ql.length
      ? ql.map((l) => ({
          title: str(l, 'title'),
          unit: str(l, 'unit'),
          qty: String(l.quantity ?? '1'),
          unit_price: String(l.price ?? '0.00'),
          taxPercent: String(Math.round(Number(l.tax_rate || 0.13) * 100)),
          gift: Boolean(l.gift),
        }))
      : [blankLine()],
  })
  // taxPercent 仅做界面展示转换；提交时 percentage 字符串精确转换
  for (const l of editForm.lines) {
    const raw = ql.find((x) => str(x, 'title') === l.title)
    if (raw) l.taxPercent = ratioToPercentNumber(String(raw.tax_rate || '0.13'))
  }
  resetEditorScope()
  editorOpen.value = true
}

function ratioToPercentNumber(rate: string): string {
  // 用精确百分比字符串计算（rate * 100）避免浮点
  try {
    const clean = rate.trim()
    if (!clean.includes('.')) return String(Number(clean + '00'))
    const [i, f = ''] = clean.split('.')
    return percentString(i + f.padEnd(4, '0').slice(0, Math.max(4, f.length)))
  } catch {
    return '13'
  }
}

function percentString(digits: string): string {
  const n = BigInt(digits || '0')
  const whole = n / 10000n
  const rem = (n % 10000n).toString().padStart(4, '0').replace(/0+$/, '')
  return rem ? `${whole}.${rem}` : String(whole)
}

function addLine() {
  editForm.lines.push(blankLine())
}
function removeLine(i: number) {
  if (editForm.lines.length <= 1) return
  editForm.lines.splice(i, 1)
}

async function submitEditor() {
  editPrecheck.value = ''
  serverQuoteReceipt.value = null
  const today = todayInBusinessTz(new Date())
  if (!editForm.opportunity_id) {
    editPrecheck.value = '请选择报价所属商机（关联客户由商机唯一确定且不可更换）'
    return
  }
  if (!editForm.valid_until || editForm.valid_until < today) {
    editPrecheck.value = `有效期 valid_until 不得早于报价日 ${today}`
    return
  }
  if (!editForm.lines.length || editForm.lines.length > 200) {
    editPrecheck.value = '报价明细行数需在 1~200 之间'
    return
  }
  for (let i = 0; i < editForm.lines.length; i += 1) {
    const l = editForm.lines[i]
    if (!l.title.trim() || l.title.trim().length > 180) {
      editPrecheck.value = `第 ${i + 1} 行名称必填且不超过 180 字符`
      return
    }
    if (!l.unit.trim() || l.unit.trim().length > 24) {
      editPrecheck.value = `第 ${i + 1} 行单位必填且不超过 24 字符`
      return
    }
  }
  if (!previewTotals.value.valid) {
    editPrecheck.value = previewTotals.value.error || '报价金额预览校验未通过'
    return
  }

  editSaving.value = true
  try {
    // create_quote 若带 If-Match 校验的是商机 opportunity.row_version，先重读最新版本
    const freshOpps = await listRecords('crm-opportunity')
    const freshOpp = freshOpps.find((o) => str(o, 'id') === editForm.opportunity_id)
    if (!freshOpp) {
      editPrecheck.value = '目标商机不在当前可见范围内，未发送报价请求'
      return
    }
    const body = buildCreateQuoteBody({
      ...(editPrior.value ? { priorId: str(editPrior.value, 'id') } : {}),
      validUntil: editForm.valid_until,
      taxIncluded: editForm.tax_included,
      discount: editForm.discount,
      lines: editForm.lines.map((l) => ({
        title: l.title,
        unit: l.unit,
        qty: l.qty,
        unit_price: l.gift ? '0.00' : l.unit_price,
        tax_rate: safePercentRatio(l.taxPercent),
        gift: l.gift,
      })),
      terms: editForm.terms,
    })
    await ctx.runAction('quote.create', () => crmB2Api.createQuote(editForm.opportunity_id, body, Number(freshOpp.row_version || 1), editorScope.value), {
      throwOnError: true,
      onSuccess: async (res) => {
        const qid = String(res.quote_id || '')
        const freshRow = qid ? await getRecord('crm-quote', qid).catch(() => res) : res
        serverQuoteReceipt.value = freshRow
        ElMessage.success(`报价草稿已编制成功：服务端回执 total=${formatMoney(res.total)} / tax=${formatMoney(res.tax)}（行与汇总已落库，历史版本未覆盖）`)
        await loadAll()
      },
    })
  } catch (err) {
    editPrecheck.value = err instanceof Error ? err.message : String(err)
  } finally {
    editSaving.value = false
  }
}

function openDetail(q: Row) {
  detailQuote.value = q
  detailOpen.value = true
  diffVisible.value = false
  diffRows.value = []
}

function openQuoteTransition(row: Row, opt: TransitionOption) {
  quoteActTarget.value = { row, opt }
  quoteActReason.value = opt.reasonDefault
  quoteActOpen.value = true
}

async function submitQuoteTransition() {
  if (!quoteActTarget.value || !quoteActReason.value.trim()) return
  const { row, opt } = quoteActTarget.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'crm-quote',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.quoteAction(str(row, 'id'), opt.act, quoteActReason.value.trim(), v),
  onSuccess: async (res) => {
        quoteActOpen.value = false
        await loadAll()
        if (detailQuote.value && str(detailQuote.value, 'id') === str(row, 'id')) {
          const fresh = quotes.value.find((q) => str(q, 'id') === str(row, 'id'))
          if (fresh) detailQuote.value = fresh
          else detailQuote.value = { ...detailQuote.value, status: res.status, row_version: res.row_version }
        }
      },
})
}

function openDeliver() {
  deliverForm.contact_id = recipientOptions.value[0]?.id || ''
  deliverForm.channel = 'portal'
  deliverForm.expireLocal = ''
  deliverPrecheck.value = ''
  deliverReceipt.value = null
  deliverOpen.value = true
}

async function submitDeliver() {
  const q = detailQuote.value
  if (!q || deliverSaving.value) return
  deliverPrecheck.value = ''
  if (detailDeliveryBlockReason.value) {
    deliverPrecheck.value = detailDeliveryBlockReason.value
    return
  }
  if (!deliverForm.contact_id.trim()) {
    deliverPrecheck.value = '请选择或输入接收人 contact_id（须属于该报价客户且已绑定有效客户成员）'
    return
  }
  let expireIso: string | undefined
  if (deliverForm.expireLocal.trim()) {
    expireIso = localInputToRfc3339(deliverForm.expireLocal)
    const maxEnd = Date.parse(`${str(q, 'valid_until').slice(0, 10)}T23:59:59+08:00`)
    if (Date.parse(expireIso) > maxEnd) {
      deliverPrecheck.value = `链接到期时间不得超过报价有效期当天 23:59:59（服务端将返回 422 expire_at）`
      return
    }
  }
  deliverSaving.value = true
  try {
    await ctx.runAction('quote.deliver', () =>
      crmB2Api.sendDelivery(str(q, 'id'), {
        contact_id: deliverForm.contact_id.trim(),
        channel: deliverForm.channel,
        ...(expireIso ? { expire_at: expireIso } : {}),
      }, Number(q.row_version || 1)), {
        throwOnError: true,
        onSuccess: async (res) => {
          deliverReceipt.value = res
          ElMessage.success('报价已投递：服务端已生成 delivery_id 并落库接收成员（不返回明文访问令牌）')
          await loadAll()
          const fresh = quotes.value.find((x) => str(x, 'id') === str(q, 'id'))
          if (fresh) detailQuote.value = fresh
        },
      },
    )
  } catch (err) {
    deliverPrecheck.value = err instanceof Error ? err.message : String(err)
  } finally {
    deliverSaving.value = false
  }
}

function computeDiff() {
  if (!detailQuote.value || !diffOtherId.value) return
  const other = quotes.value.find((q) => str(q, 'id') === diffOtherId.value)
  if (!other) return
  diffRows.value = diffQuoteVersions(detailLines.value, lines.value.filter((l) => str(l, 'quote_id') === str(other, 'id')))
  diffVisible.value = true
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="报价编制与发送" ui-code="UI-02-12" description="金额一律十进制字符串与 NUMERIC 精确计算（禁浮点运算）；已出具/确认版本不可覆盖改行，只能新建版本；仅当前有效 active 版本可投递">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 报价编制与发送</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="file.export" label="受控导出" plain @click="exportOpen = true" />
        <ActionButton rule-id="quote.create" label="编制报价版本" test-id="create-quote-btn" @click="openCreate()" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G10', 'B2-FE-G12']" />

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="oppFilter" filterable clearable placeholder="按商机筛选（留空显示全部可见报价）" style="width: 300px" data-test="quote-opp-filter">
          <el-option v-for="o in opps" :key="str(o, 'id')" :value="str(o, 'id')" :label="`${str(o, 'code')} · ${str(o, 'name')}`" />
        </el-select>
        <el-select v-model="statusFilter" clearable placeholder="全部报价状态" class="small" style="width: 170px">
          <el-option v-for="s in ['draft', 'pending', 'active', 'confirmed', 'expired', 'void', 'rejected']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-checkbox v-model="expiringOnly">仅 7 天内到期的当前有效报价</el-checkbox>
        <el-input v-model="keyword" clearable placeholder="搜索报价编号" style="width: 180px" />
      </div>

      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table :data="paged.items" v-loading="loading" row-key="id">
        <el-table-column label="报价编号" width="155" fixed="left">
          <template #default="{ row }">
            <el-button link type="primary" style="font-weight: 700" :data-test="`quote-code-${row.id}`" @click="openDetail(row)">{{ row.code }}</el-button>
          </template>
        </el-table-column>
        <el-table-column label="版本" width="110">
          <template #default="{ row }">V{{ row.revision }} <el-tag v-if="row.current_flag" size="small" type="success">当前有效</el-tag></template>
        </el-table-column>
        <el-table-column label="所属商机 / 客户" min-width="180">
          <template #default="{ row }">{{ str(opps.find((o) => str(o, 'id') === str(row, 'opportunity_id')) || {}, 'name') || str(row, 'opportunity_id').slice(0, 8) }}</template>
        </el-table-column>
        <el-table-column label="状态" width="110"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template></el-table-column>
        <el-table-column label="含税/总价" width="140"><template #default="{ row }"><strong>{{ formatMoney(row.total) }}</strong></template></el-table-column>
        <el-table-column prop="valid_until" label="有效期至" width="120" />
        <el-table-column label="投递/确认时间" min-width="165"><template #default="{ row }">{{ row.confirmed_at ? formatDateTime(str(row, 'confirmed_at')) : formatDateTime(str(row, 'sent_at')) }}</template></el-table-column>
        <el-table-column label="操作" width="340" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px">
              <el-button size="small" link type="primary" @click="openDetail(row)">明细 / 发送</el-button>
              <ActionButton rule-id="quote.create" label="新建版本" link @click="openFromPrior(row)" />
              <ActionButton
                v-if="str(row, 'status') === 'draft'"
                rule-id="quote.issue"
                label="直接出具"
                link
                type="success"
                :test-id="`issue-quote-${row.id}`"
                @click="openQuoteTransition(row, { label: '直接出具', act: 'sm0228-1-a02', ruleId: 'quote.issue', reasonDefault: '符合免审条件，直接出具生效' })"
              />
              <ActionButton rule-id="quote.deliver" label="投递" link :disabled-reason="str(row, 'status') === 'active' && row.current_flag === true ? '' : '仅当前有效 active 报价可发送'" @click="openDetail(row); openDeliver()" />
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!paged.items.length && !loading" :filter-empty="Boolean(oppFilter || statusFilter || expiringOnly)" description="暂无报价版本（选择商机后点击「编制报价版本」新建）" :can-create="ctx.canDo('quote.create')" create-label="编制报价版本" @clear="oppFilter = ''; statusFilter = ''; expiringOnly = false; keyword = ''" @create="openCreate()" />
      <div v-if="filteredQuotes.length" class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filteredQuotes.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <!-- 编制抽屉 -->
    <el-drawer v-model="editorOpen" :title="editPrior ? `新建报价版本（基于 ${editPrior.code} V${editPrior.revision} 复制）` : '编制新报价版本（API-02-018）'" size="960px" data-test="quote-editor-drawer">
      <el-alert type="info" :closable="false" show-icon title="版本与金额红线" description="修改已出具/已发送/已确认报价必须生成新 draft 版本（prior_id 复制明细），绝不直接覆盖历史行。整单优惠只扣减一次；服务端用 BigDecimal 计算 subtotal/tax/total，落库金额以服务端返回为准。" style="margin-bottom: 14px" />

      <el-form label-position="top" @submit.prevent="submitEditor">
        <div style="display: grid; grid-template-columns: 2fr 1fr 1fr 1fr; gap: 12px">
          <el-form-item label="所属商机（客户由商机锁定，不可换）" required>
            <el-select v-model="editForm.opportunity_id" filterable :disabled="Boolean(editPrior)" style="width: 100%" data-test="quote-editor-opp">
              <el-option v-for="o in opps.filter((x) => !['won', 'lost'].includes(str(x, 'state')))" :key="str(o, 'id')" :value="str(o, 'id')" :label="`${str(o, 'name')}（客户 ${str(o, 'customer_id').slice(0, 8)}…）`" />
            </el-select>
          </el-form-item>
          <el-form-item label="关联客户（只读）"><el-input :model-value="customers.find((c) => str(c, 'id') === editorCustomerId)?.name || editorCustomerId || '—'" readonly /></el-form-item>
          <el-form-item label="有效期至 valid_until" required><el-date-picker v-model="editForm.valid_until" type="date" value-format="YYYY-MM-DD" style="width: 100%" data-test="quote-valid-until" /></el-form-item>
          <el-form-item label="含税方式 tax_included"><el-switch v-model="editForm.tax_included" active-text="含税" inactive-text="未税" /></el-form-item>
        </div>

        <div class="panel-title" style="font-size: 15px">
          <span>报价明细行（lines：qty 正数 · unit_price 两位小数 · taxPercent 界面百分比 → 提交转比例字符串）</span>
          <el-button size="small" type="primary" plain data-test="add-quote-line" @click="addLine">+ 添加明细行</el-button>
        </div>

        <el-table :data="editForm.lines" size="small" border data-test="quote-lines-editor">
          <el-table-column label="#" width="45"><template #default="{ $index }">{{ $index + 1 }}</template></el-table-column>
          <el-table-column label="赠送" width="65"><template #default="{ row }"><el-checkbox v-model="row.gift" /></template></el-table-column>
          <el-table-column label="名称 title（≤180）" min-width="190">
            <template #default="{ row, $index }"><el-input v-model="row.title" :data-test="`line-title-${$index}`" placeholder="如 软件授权 / 实施服务" /></template>
          </el-table-column>
          <el-table-column label="单位" width="90"><template #default="{ row }"><el-input v-model="row.unit" maxlength="24" /></template></el-table-column>
          <el-table-column label="数量 qty" width="95"><template #default="{ row }"><el-input v-model="row.qty" class="mono" data-test="line-qty-0" /></template></el-table-column>
          <el-table-column label="单价 unit_price（2 位小数）" width="135"><template #default="{ row }"><el-input v-model="row.unit_price" :disabled="row.gift" class="mono" :placeholder="row.gift ? '0.00' : '10000.00'" /></template></el-table-column>
          <el-table-column label="税率 %" width="95"><template #default="{ row }"><el-input v-model="row.taxPercent" class="mono" placeholder="13" /></template></el-table-column>
          <el-table-column label="操作" width="80"><template #default="{ $index }"><el-button size="small" link type="danger" :disabled="editForm.lines.length <= 1" @click="removeLine($index)">删行</el-button></template></el-table-column>
        </el-table>

        <div class="quote-summary-bar" data-test="quote-preview-totals">
          <div>明细合计 subtotal：<strong>{{ formatMoney(previewTotals.subtotal) }}</strong></div>
          <div style="display: flex; align-items: center; gap: 6px">整单优惠 discount：<el-input v-model="editForm.discount" size="small" class="mono" style="width: 110px" /> <span>{{ formatMoney(previewTotals.discount) }}</span></div>
          <div>税额 tax：<strong>{{ formatMoney(previewTotals.tax) }}</strong></div>
          <div style="color: #1553C7; font-size: 16px">总计预览：<strong>{{ formatMoney(previewTotals.total) }}</strong></div>
        </div>
        <div v-if="previewTotals.error" class="field-error-msg">{{ previewTotals.error }}</div>

        <el-divider content-position="left">对客商务条款 terms（仅对客条款，内部备注/底价不入 terms）</el-divider>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="授权方式 license"><el-input v-model="editForm.terms.license" /></el-form-item>
          <el-form-item label="付款方式 payment"><el-input v-model="editForm.terms.payment" /></el-form-item>
          <el-form-item label="交付说明 delivery"><el-input v-model="editForm.terms.delivery" /></el-form-item>
          <el-form-item label="服务范围 scope"><el-input v-model="editForm.terms.scope" /></el-form-item>
        </div>

        <div v-if="editPrecheck" class="field-error-msg" role="alert" data-test="quote-editor-error">{{ editPrecheck }}</div>
        <el-alert v-if="serverQuoteReceipt" type="success" :closable="false" show-icon title="服务端真实回执与回读核对" data-test="quote-server-receipt" style="margin-top: 10px">
          <div>quote_id：<span class="mono">{{ serverQuoteReceipt.quote_id || serverQuoteReceipt.id }}</span> · status：{{ serverQuoteReceipt.status || 'draft' }} · current_flag：{{ serverQuoteReceipt.current_flag }}</div>
          <div>服务端计算：total = <strong>{{ formatMoney(serverQuoteReceipt.total) }}</strong>，tax = <strong>{{ formatMoney(serverQuoteReceipt.tax) }}</strong>，row_version = v{{ serverQuoteReceipt.row_version }}</div>
          <div class="actions-row" style="margin-top: 8px">
            <el-button size="small" type="primary" @click="openDetail(serverQuoteReceipt); editorOpen = false">打开该报价进行出具 / 投递</el-button>
          </div>
        </el-alert>
      </el-form>

      <template #footer>
        <el-button @click="editorOpen = false">关闭</el-button>
        <ActionButton rule-id="quote.create" label="保存新草稿版本" :loading="editSaving" test-id="submit-quote-editor" @click="submitEditor" />
      </template>
    </el-drawer>

    <!-- 报价详情抽屉 -->
    <el-drawer v-model="detailOpen" :title="`报价详情 · ${str(detailQuote, 'code')} V${detailQuote?.revision || ''}`" size="880px" data-test="quote-detail-drawer">
      <template v-if="detailQuote">
        <div class="actions-row" style="margin-bottom: 12px">
          <StatusPill :value="detailQuote.status" :label="enumLabel(detailQuote.status)" />
          <el-tag size="small" :type="detailQuote.current_flag ? 'success' : 'info'">{{ detailQuote.current_flag ? '当前有效 current_flag=true' : '非当前版本' }}</el-tag>
          <span class="muted">有效期至：{{ detailQuote.valid_until }} · row_version=v{{ detailQuote.row_version }}</span>
          <ActionButton rule-id="quote.create" label="以此版新建版本" plain @click="openFromPrior(detailQuote); detailOpen = false" />
        </div>

        <div class="quote-kpis">
          <div><span class="muted">subtotal 小计</span><strong>{{ formatMoney(detailQuote.subtotal) }}</strong></div>
          <div><span class="muted">discount 整单优惠</span><strong><RecordField field="discount" :value="detailQuote.discount" /></strong></div>
          <div><span class="muted">tax 税额</span><strong>{{ formatMoney(detailQuote.tax) }}</strong></div>
          <div><span class="muted">total 总价（{{ detailQuote.tax_included ? '含税' : '未税口径' }}）</span><strong class="text-danger">{{ formatMoney(detailQuote.total) }}</strong></div>
        </div>
        <p v-if="detailQuote.confirmed_at" style="color: #16a34a; font-size: 13px">客户已于 {{ formatDateTime(str(detailQuote, 'confirmed_at')) }} 确认（只读回读；确认不等于签约成交）。</p>

        <h4>报价明细行（quote_id 维度只读；非 draft 版本不可改行）</h4>
        <el-table :data="detailLines" size="small" border>
          <el-table-column prop="line_no" label="#" width="50" />
          <el-table-column prop="title" label="名称" min-width="180" />
          <el-table-column prop="unit" label="单位" width="80" />
          <el-table-column label="数量" width="90"><template #default="{ row }">{{ row.quantity }}</template></el-table-column>
          <el-table-column label="单价" width="120"><template #default="{ row }">{{ formatMoney(row.price) }}</template></el-table-column>
          <el-table-column label="税率" width="80"><template #default="{ row }">{{ ratioToPercentText(row.tax_rate) }}</template></el-table-column>
          <el-table-column label="金额" width="120"><template #default="{ row }">{{ formatMoney(row.amount) }}</template></el-table-column>
        </el-table>

        <!-- 双版本对比 -->
        <div class="actions-row" style="margin: 14px 0">
          <el-select v-model="diffOtherId" size="small" placeholder="选择同商机另一版本对比" style="width: 260px" @change="computeDiff">
            <el-option v-for="q in sameOppOtherQuotes" :key="str(q, 'id')" :value="str(q, 'id')" :label="`对比 ${str(q, 'code')} V${q.revision}（${enumLabel(q.status)}）`" />
          </el-select>
          <el-button size="small" :disabled="!diffOtherId" @click="computeDiff">生成双版本差异</el-button>
          <span class="muted" style="font-size: 12px">导出 PDF/Excel 接口未定义（TBD-07），仅提供列表受控 CSV 导出。</span>
        </div>
        <div v-if="diffVisible">
          <el-table v-if="diffRows.length" :data="diffRows.flatMap((r) => r.changes.map((c) => ({ ...c, lineNo: r.lineNo, title: r.title })))" size="small" border>
            <el-table-column prop="lineNo" label="行号" width="60" />
            <el-table-column prop="title" label="明细项" width="140" />
            <el-table-column prop="label" label="字段" width="80" />
            <el-table-column prop="a" label="当前查看版本" min-width="120" />
            <el-table-column prop="b" label="对比版本" min-width="120" />
          </el-table>
          <el-alert v-else type="success" :closable="false" title="两版本明细逐行一致" />
        </div>

        <!-- 流转动作 -->
        <el-divider content-position="left">报价流转（SM0228-1）</el-divider>
        <TransitionActionGroup kind="quote" :row="detailQuote" @trigger="openQuoteTransition(detailQuote, $event)" />
        <div v-if="!['draft', 'active'].includes(str(detailQuote, 'status'))" class="muted" style="font-size: 12px; margin-top: 6px">
          rejected/expired/void 为终态或不可出具状态；驳回后请以「以此版新建版本」生成新 draft。
        </div>

        <!-- 投递发送 -->
        <el-divider content-position="left">投递发送（API-02-019）与客户确认联动</el-divider>
        <div class="actions-row">
          <ActionButton
            rule-id="quote.deliver"
            label="发送报价给联系人"
            :disabled-reason="detailDeliveryBlockReason"
            test-id="open-deliver-btn"
            @click="openDeliver"
          />
          <el-button size="small" plain type="primary" data-test="open-quote-readonly-view" @click="router.push({ path: '/crm/quotes/view', query: { quote: str(detailQuote, 'id') } })">客户确认只读视图（UI-02-13）→</el-button>
          <el-button size="small" disabled title="合同起草 API-03-002 属模块 03 B3，未上线">转合同草稿（B3 开放，当前禁用）</el-button>
        </div>
        <p class="muted" style="font-size: 12px; margin-top: 8px">发送条件：status=active 且 current_flag=true 且未过期。服务端把投递绑定到接收人对应的有效客户成员（iam_member.contact_id），仅该成员本人可在客户会话确认。</p>

        <el-table :data="detailDeliveries" size="small" border style="margin-top: 10px">
          <el-table-column label="投递 ID" min-width="150"><template #default="{ row }"><span class="mono">{{ str(row, 'id').slice(0, 8) }}…</span></template></el-table-column>
          <el-table-column label="渠道" width="110"><template #default="{ row }">{{ maskDeliverySummary(row, Date.now()).channel }}</template></el-table-column>
          <el-table-column label="发送时间" width="165"><template #default="{ row }">{{ maskDeliverySummary(row, Date.now()).sentAt }}</template></el-table-column>
          <el-table-column label="投递派生状态" width="115"><template #default="{ row }"><StatusPill :value="maskDeliverySummary(row, Date.now()).status === '已确认' ? 'confirmed' : maskDeliverySummary(row, Date.now()).status === '已发送' ? 'sent' : 'disabled'" :label="maskDeliverySummary(row, Date.now()).status" /></template></el-table-column>
          <el-table-column label="确认时间" min-width="165"><template #default="{ row }">{{ row.confirmed_at ? formatDateTime(str(row, 'confirmed_at')) : '待客户确认' }}</template></el-table-column>
        </el-table>
        <p class="muted" style="font-size: 11px">安全提示：投递记录中的 access_hash 为凭据摘要，界面绝不展示或复制。</p>
      </template>
    </el-drawer>

    <!-- 流转原因 -->
    <el-dialog v-model="quoteActOpen" :title="`报价操作 · ${quoteActTarget?.opt.label || ''}`" width="500px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <p class="muted" style="font-size: 13px">动作码 <code class="mono">{{ quoteActTarget?.opt.act }}</code> · 目标报价 {{ quoteActTarget?.row.code }} V{{ quoteActTarget?.row.revision }}</p>
      <el-alert v-if="quoteActTarget?.opt.act === 'sm0228-1-a01'" type="warning" :closable="false" show-icon title="送审分支说明（模块 10 B5）" description="提交送审后报价进入 pending；完整审批中心属 B5。B2 免审主路径建议使用草稿「直接出具（免审）」。" style="margin-bottom: 12px" />
      <el-input v-model="quoteActReason" type="textarea" :rows="3" maxlength="500" show-word-limit placeholder="操作原因（1~500 字）" data-test="quote-act-reason" />
      <template #footer>
        <el-button @click="quoteActOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!quoteActReason.trim()" data-test="submit-quote-act" @click="submitQuoteTransition">确认提交</el-button>
      </template>
    </el-dialog>

    <!-- 投递弹窗 -->
    <el-dialog v-model="deliverOpen" title="发送报价（API-02-019 受控投递）" width="560px" data-test="deliver-dialog">
      <div v-if="detailDeliveryBlockReason" class="field-error-msg" role="alert">{{ detailDeliveryBlockReason }}</div>
      <div v-if="deliverPrecheck" class="field-error-msg" role="alert" data-test="deliver-error">{{ deliverPrecheck }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitDeliver">
        <el-form-item label="接收联系人 contact_id（须属该客户并绑定有效成员）" required>
          <el-select v-model="deliverForm.contact_id" filterable allow-create style="width: 100%" data-test="deliver-contact-select">
            <el-option v-for="o in recipientOptions" :key="o.id" :value="o.id" :label="o.label" />
          </el-select>
        </el-form-item>
        <el-form-item label="发送渠道 channel" required>
          <el-select v-model="deliverForm.channel" style="width: 100%" data-test="deliver-channel"><el-option v-for="c in QUOTE_CHANNELS" :key="c.value" :label="c.label" :value="c.value" /></el-select>
        </el-form-item>
        <el-form-item label="访问链接到期时间 expire_at（可选，不得超过 valid_until 23:59:59）">
          <el-date-picker v-model="deliverForm.expireLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" placeholder="默认报价有效期当天 23:59:59（北京时间）" />
        </el-form-item>
      </el-form>

      <el-alert v-if="deliverReceipt" type="success" :closable="false" show-icon title="投递成功回执" data-test="deliver-success-receipt" style="margin-top: 10px">
        <div>delivery_id：<span class="mono">{{ deliverReceipt.delivery_id }}</span></div>
        <div>报价新 row_version：v{{ deliverReceipt.row_version }}</div>
        <div class="muted" style="font-size: 12px">访问令牌明文不在接口响应中返回，服务端仅保存哈希摘要；客户须用接收成员本人客户会话查看与确认。</div>
      </el-alert>

      <template #footer>
        <el-button @click="deliverOpen = false">关闭</el-button>
        <ActionButton rule-id="quote.deliver" label="确认投递" :loading="deliverSaving" :disabled-reason="detailDeliveryBlockReason" test-id="submit-deliver-btn" @click="submitDeliver" />
      </template>
    </el-dialog>

    <ExportCsvDialog v-model="exportOpen" object-type="crm-quote" object-label="报价版本" />
  </div>
</template>

<style scoped>
.quote-summary-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  background: #f4f8ff;
  padding: 14px 16px;
  border-radius: 8px;
  margin: 14px 0;
  font-size: 13px;
}
.quote-kpis {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
  margin-bottom: 12px;
}
.quote-kpis > div {
  background: #f8faff;
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
</style>
