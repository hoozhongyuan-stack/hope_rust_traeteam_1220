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
import SiteSelect from '@/components/b2/SiteSelect.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import PublicFormSandbox from '@/components/b2/PublicFormSandbox.vue'
import SafeJsonView from '@/components/b2/SafeJsonView.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, cmsB2Api, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import {
  FORM_FIELD_TYPES,
  FORM_KIND_OPTIONS,
  FORM_MAPPINGS,
  validateFormDesign,
  type FormFieldDraft,
} from '@/lib/b2Catalog'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import type { TransitionOption } from '@/lib/b2Logic'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const forms = ref<Row[]>([])
const submissions = ref<Row[]>([])
const inquiries = ref<Row[]>([])
const leads = ref<Row[]>([])
const customers = ref<Row[]>([])
const inquiryForbidden = ref(false)
const loading = ref(true)
const error = ref<unknown>(null)

const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const activeTab = ref(typeof route.query.tab === 'string' ? route.query.tab : 'config')

const formStatusFilter = ref('')
const subStateFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)

// 表单设计器
const designerOpen = ref(false)
const designCode = ref('consult_form')
const designTitle = ref('预约演示咨询')
const designKind = ref('demo')
const designFields = ref<FormFieldDraft[]>([])
const fieldTypeToAdd = ref('text')
const designLimit = ref(60)
const designWindow = ref(60)
const designChallenge = ref(false)
const designMessage = ref('提交成功，顾问将尽快与您联系')
const designToCrm = ref(true)
const designRedirect = ref('')
const designError = ref('')

// 沙盒
const sandboxOpen = ref(false)
const sandboxFormId = ref('')
const sandboxSiteId = ref('')
const sandboxSourceTitle = ref('')

// 提交详情
const subDetailOpen = ref(false)
const subDetail = ref<Row | null>(null)

// 动作弹窗（通用流转 / inquiry 核实）
const actionOpen = ref(false)
const actionReason = ref('')
const actionExtra = reactive({ lead_id: '', customer_id: '', pool_id: '' })
const actionTarget = ref<{ kind: 'submission' | 'inquiry' | 'form'; row: Row; opt: TransitionOption } | null>(null)

const siteForms = computed(() => forms.value.filter((f) => !siteId.value || str(f, 'site_id') === siteId.value))
const filteredForms = computed(() => siteForms.value.filter((f) => !formStatusFilter.value || str(f, 'status') === formStatusFilter.value))

const inquiryBySubmission = computed(() => {
  const m = new Map<string, Row>()
  inquiries.value.forEach((i) => m.set(str(i, 'submission_id'), i))
  return m
})

const filteredSubmissions = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return submissions.value.filter((s) => {
    if (siteId.value && str(s, 'site_id') !== siteId.value) return false
    if (subStateFilter.value && str(s, 'process_state') !== subStateFilter.value) return false
    if (kw && !`${str(s, 'request_key')} ${JSON.stringify(s.payload || {})}`.toLowerCase().includes(kw)) return false
    return true
  })
})
const pagedSubs = computed(() => paginate(filteredSubmissions.value, page.value, pageSize.value))

const reviewInquiries = computed(() =>
  inquiries.value.filter((i) => str(i, 'result') === 'review'),
)

watch([siteId, activeTab], ([s, t]) => {
  page.value = 1
  router.replace({ query: { ...route.query, site: s || undefined, tab: t } })
})

async function loadAll() {
  loading.value = true
  error.value = null
  inquiryForbidden.value = false
  try {
    await Promise.all([
      ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)),
      ctx.guardedLoad('cms-form', () => listRecords('cms-form'), (r) => (forms.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-submission', () => listRecords('cms-submission'), (r) => (submissions.value = r)),
    ])
    // crm-inquiry 独立鉴权：403 时仅提示「已转 CRM 交接（详情无权限）」，不拖垮整页
    if (!ctx.forbiddenResources.has('crm-inquiry')) {
      const ok = await ctx.guardedLoad('crm-inquiry', () => listRecords('crm-inquiry'), (r) => (inquiries.value = r), () => {
        inquiryForbidden.value = true
        inquiries.value = []
      })
      if (!ok) inquiryForbidden.value = true
    } else {
      inquiryForbidden.value = true
    }
    if (ctx.canDo('lead.create') || ctx.decisionOf('lead.create').allowed || session.can('API-02-078')) {
      await ctx.guardedLoad('crm-lead', () => listRecords('crm-lead'), (r) => (leads.value = r))
    }
    if (session.can('API-02-079')) {
      await ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r))
    }
    if (!siteId.value && sites.value.length) {
      const act = sites.value.find((s) => str(s, 'status') === 'active') || sites.value[0]
      siteId.value = str(act, 'id')
    }
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = submissions.value.find((s) => str(s, 'id') === focus)
      if (found) {
        activeTab.value = 'submissions'
        openSubDetail(found)
      }
    }
  })
})

function defaultFormFields(): FormFieldDraft[] {
  return [
    { key: 'person', label: '您的姓名', type: 'text', required: true, mapping: 'person' },
    { key: 'mobile', label: '手机号码', type: 'mobile', required: true, mapping: 'mobile' },
    { key: 'company', label: '公司名称', type: 'text', required: false, mapping: 'company' },
    { key: 'demand', label: '需求说明', type: 'textarea', required: false, mapping: 'demand' },
  ]
}

function openDesigner() {
  designCode.value = `consult_${Date.now().toString(36).slice(-4)}`
  designTitle.value = '预约演示咨询'
  designKind.value = 'demo'
  designFields.value = defaultFormFields()
  designLimit.value = 60
  designWindow.value = 60
  designChallenge.value = false
  designMessage.value = '提交成功，顾问将尽快与您联系'
  designToCrm.value = true
  designRedirect.value = ''
  designError.value = ''
  designerOpen.value = true
}

function addField() {
  const t = FORM_FIELD_TYPES.find((x) => x.value === fieldTypeToAdd.value) || FORM_FIELD_TYPES[0]
  let idx = 1
  let key = `${t.value}_${idx}`
  while (designFields.value.some((f) => f.key === key)) key = `${t.value}_${++idx}`
  const mapGuess: Record<string, string> = { mobile: 'mobile', phone: 'phone', email: 'email', consent: '' }
  designFields.value.push({ key, label: t.label, type: t.value, required: t.value === 'consent', mapping: mapGuess[t.value] ?? '' })
}

function moveField(i: number, d: number) {
  const t = i + d
  if (t < 0 || t >= designFields.value.length) return
  const arr = [...designFields.value]
  const [it] = arr.splice(i, 1)
  arr.splice(t, 0, it)
  designFields.value = arr
}

function removeField(i: number) {
  if (designFields.value.length <= 1) return
  designFields.value.splice(i, 1)
}

async function submitDesigner() {
  designError.value = ''
  const err = validateFormDesign({
    code: designCode.value,
    title: designTitle.value,
    fields: designFields.value,
    redirect: designRedirect.value,
    limit: designLimit.value,
    windowSeconds: designWindow.value,
  })
  if (err) {
    designError.value = err
    return
  }
  if (!siteId.value) {
    designError.value = '请先选择目标站点'
    return
  }
  const fieldsPayload = designFields.value.map((f) => ({
    key: f.key.trim(),
    type: f.type,
    required: Boolean(f.required),
    ...(f.mapping ? { mapping: f.mapping } : {}),
  }))
  const success_action: Row = {
    message: designMessage.value.trim() || '提交成功',
    to_crm: designToCrm.value,
  }
  if (designRedirect.value.trim()) success_action.redirect = designRedirect.value.trim()

  const freshSites = await listRecords('cms-site').catch(() => sites.value)
  const site = freshSites.find((s) => str(s, 'id') === siteId.value)
  if (!site) {
    designError.value = '目标站点不在当前可见范围内'
    return
  }
  await ctx.runAction(
    'form.create',
    () =>
      cmsB2Api.createForm(
        siteId.value,
        {
          code: designCode.value.trim(),
          title: designTitle.value.trim(),
          kind: designKind.value,
          fields: fieldsPayload,
          guard: { limit: designLimit.value, window_seconds: designWindow.value, challenge: designChallenge.value },
          success_action,
        },
        Number(site.row_version || 1),
      ),
    {
      successText: '表单草稿版本已创建（status=draft），启用后按 success_action.to_crm 决定是否写入 route_crm 转 CRM',
      onSuccess: async () => {
        designerOpen.value = false
        await loadAll()
      },
    },
  )
}

function openSandbox(row: Row) {
  sandboxFormId.value = str(row, 'id')
  sandboxSiteId.value = str(row, 'site_id')
  sandboxSourceTitle.value = `${str(row, 'title')}（${str(row, 'code')} V${row.revision} · ${enumLabel(row.status)}）`
  sandboxOpen.value = true
}

function openSubDetail(row: Row) {
  subDetail.value = row
  subDetailOpen.value = true
}

function startAction(kind: 'submission' | 'inquiry' | 'form', row: Row, opt: TransitionOption) {
  actionTarget.value = { kind, row, opt }
  actionReason.value = opt.reasonDefault
  actionExtra.lead_id = ''
  actionExtra.customer_id = ''
  actionExtra.pool_id = ''
  actionOpen.value = true
}

async function submitAction() {
  if (!actionTarget.value || !actionReason.value.trim()) return
  const { kind, row, opt } = actionTarget.value
  if (kind === 'inquiry' && opt.act === 'sm0209-1-a02' && !actionExtra.lead_id && !actionExtra.customer_id) {
    ElMessage.warning('确认追加必须选择一个目标线索 lead_id 或目标客户 customer_id')
    return
  }
  let body: Row = { reason: actionReason.value.trim() }
  if (kind === 'inquiry') {
    body = {
      reason: actionReason.value.trim(),
      ...(actionExtra.lead_id ? { lead_id: actionExtra.lead_id } : {}),
      ...(actionExtra.customer_id ? { customer_id: actionExtra.customer_id } : {}),
    }
  }
  const slug = kind === 'submission' ? 'cms-submission' : kind === 'form' ? 'cms-form' : ''
  const task = kind === 'inquiry'
    ? () => crmB2Api.inquiryAction(str(row, 'id'), opt.act, body as { reason: string; lead_id?: string; customer_id?: string }, Number(row.row_version || 1))
    : () => cmsB2Api.cmsAction(slug, str(row, 'id'), opt.act, body, Number(row.row_version || 1))

  await ctx.runTransition(opt.ruleId, {
  resource: (kind === 'inquiry' ? 'crm-inquiry' : slug),
  id: str(row, 'id'),
  row: row,
  send: (v: number) => kind === 'inquiry' ? crmB2Api.inquiryAction(str(row, 'id'), opt.act, body as { reason: string; lead_id?: string; customer_id?: string }, v) : cmsB2Api.cmsAction(slug, str(row, 'id'), opt.act, body, v),
  onSuccess: async () => {
      actionOpen.value = false
      await loadAll()
    },
})
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="获客表单与咨询记录"
      ui-code="UI-01-20"
      description="字段映射严格使用服务端白名单；success_action.to_crm 映射 route_crm；原始提交 payload 按字段权限掩码展示；失败重试沿用提交号不重复建档"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 获客表单与咨询记录</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="form.create" label="新建表单版本" test-id="create-form-btn" @click="openDesigner" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G16', 'B2-FE-G10', 'B2-FE-G09']" />

    <el-tabs v-model="activeTab" class="panel">
      <el-tab-pane label="表单配置与启停" name="config">
        <div class="query-bar">
          <SiteSelect v-model="siteId" :sites="sites" />
          <el-select v-model="formStatusFilter" clearable placeholder="全部表单状态" class="small" style="width: 160px">
            <el-option label="draft 草稿" value="draft" />
            <el-option label="active 启用中" value="active" />
            <el-option label="disabled 已停用" value="disabled" />
          </el-select>
          <span class="muted" style="font-size: 12px">启用后同站点同 code 其他启用版本会自动停用（服务端事务保证同编码互斥）。</span>
        </div>
        <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

        <el-table :data="filteredForms" v-loading="loading" row-key="id">
          <el-table-column label="编码 / 名称" min-width="200">
            <template #default="{ row }">
              <div style="font-weight: 600">{{ row.title }}</div>
              <div class="mono muted">{{ row.code }} · V{{ row.revision }}</div>
            </template>
          </el-table-column>
          <el-table-column label="类型" width="110"><template #default="{ row }">{{ row.kind }}</template></el-table-column>
          <el-table-column label="状态" width="110"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template></el-table-column>
          <el-table-column label="转 CRM（route_crm）" width="140"><template #default="{ row }"><el-tag size="small" :type="row.route_crm ? 'success' : 'info'">{{ row.route_crm ? '转交 CRM' : '仅留存不转 CRM' }}</el-tag></template></el-table-column>
          <el-table-column label="字段 / 防护" min-width="180">
            <template #default="{ row }">
              {{ Array.isArray(row.fields) ? row.fields.length : 0 }} 个字段 · 限频 {{ row.guard?.limit ?? 60 }}/{{ row.guard?.window_seconds ?? 60 }}s{{ row.guard?.challenge ? ' · 验证码' : '' }}
            </template>
          </el-table-column>
          <el-table-column label="操作" min-width="310" fixed="right">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px">
                <el-button size="small" link type="primary" @click="openSandbox(row)">表单沙盒 / 提交核对</el-button>
                <TransitionActionGroup kind="form" :row="row" @trigger="startAction('form', row, $event)" />
              </div>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock v-if="!filteredForms.length && !loading" description="当前站点暂无表单版本" :can-create="ctx.canDo('form.create')" create-label="新建表单版本" @create="openDesigner" />

        <el-divider content-position="left">待人工核实交接（crm_inquiry.result = review）</el-divider>
        <el-alert v-if="inquiryForbidden" type="info" :closable="false" title="CRM 交接详情当前账号无查看权限（403）——按字段与对象权限不展示内部交接归属信息" />
        <el-table v-else :data="reviewInquiries" size="small" border data-test="review-inquiry-table">
          <el-table-column label="交接记录" width="120"><template #default="{ row }"><span class="mono">{{ str(row, 'id').slice(0, 8) }}…</span></template></el-table-column>
          <el-table-column label="原始提交号" min-width="160"><template #default="{ row }"><span class="mono">{{ row.submission_id }}</span></template></el-table-column>
          <el-table-column label="原因" min-width="160"><template #default="{ row }">{{ row.reason || '疑似重复/身份冲突待核实' }}</template></el-table-column>
          <el-table-column label="人工核实动作" min-width="340">
            <template #default="{ row }">
              <TransitionActionGroup kind="inquiry" :row="row" @trigger="startAction('inquiry', row, $event)" />
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>

      <el-tab-pane :label="`原始咨询记录（${filteredSubmissions.length}）`" name="submissions">
        <div class="query-bar">
          <SiteSelect v-model="siteId" :sites="sites" placeholder="全部可见站点" />
          <el-select v-model="subStateFilter" clearable placeholder="全部处理状态" class="small" style="width: 170px" @change="page = 1">
            <el-option v-for="s in ['pending', 'success', 'failed', 'invalid']" :key="s" :label="enumLabel(s)" :value="s" />
          </el-select>
          <el-input v-model="keyword" clearable placeholder="搜索提交号 / 留资内容" @input="page = 1" />
          <span class="muted" style="font-size: 12px">处理状态（SM0119-1）与 CRM 交接结果（SM0209-1）分列展示，不混为一个标签。</span>
        </div>

        <el-table :data="pagedSubs.items" v-loading="loading" row-key="id" data-test="submissions-table">
          <el-table-column label="提交时间" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'submitted_at') || str(row, 'created_at')) }}</template></el-table-column>
          <el-table-column label="表单" min-width="150">
            <template #default="{ row }">{{ str(forms.find((f) => str(f, 'id') === str(row, 'form_id')) || {}, 'code') || '—' }}</template>
          </el-table-column>
          <el-table-column label="处理状态" width="110"><template #default="{ row }"><StatusPill :value="row.process_state" :label="enumLabel(row.process_state)" /></template></el-table-column>
          <el-table-column label="CRM 交接结果" min-width="160">
            <template #default="{ row }">
              <span v-if="inquiryForbidden" class="muted" style="font-size: 12px">已转 CRM 交接（详情无权限）</span>
              <StatusPill v-else-if="inquiryBySubmission.get(str(row, 'id'))" :value="inquiryBySubmission.get(str(row, 'id'))!.result" :label="enumLabel(inquiryBySubmission.get(str(row, 'id'))!.result)" />
              <span v-else class="muted">未生成交接结果 / 未启用转 CRM</span>
            </template>
          </el-table-column>
          <el-table-column label="联系方式（掩码策略）" min-width="200">
            <template #default="{ row }">
              <div style="font-size: 12px">手机：<RecordField field="phone" :value="row.payload?.phone ?? row.payload?.mobile" /></div>
              <div style="font-size: 12px">邮箱：<RecordField field="email" :value="row.payload?.email" /></div>
            </template>
          </el-table-column>
          <el-table-column label="操作" width="300" fixed="right">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px">
                <el-button size="small" link type="primary" @click="openSubDetail(row)">详情</el-button>
                <TransitionActionGroup kind="cms_submission" :row="row" @trigger="startAction('submission', row, $event)" />
              </div>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock v-if="!pagedSubs.items.length && !loading" :filter-empty="Boolean(subStateFilter || keyword)" description="暂无原始咨询提交记录" @clear="subStateFilter = ''; keyword = ''" />
        <div v-if="filteredSubmissions.length" class="pager-bar">
          <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filteredSubmissions.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" />
        </div>
      </el-tab-pane>
    </el-tabs>

    <!-- 表单设计器 -->
    <el-drawer v-model="designerOpen" title="表单设计器 · 新建版本（API-01-018）" size="900px" data-test="form-designer-drawer">
      <div v-if="designError" class="field-error-msg" role="alert" data-test="form-design-error">{{ designError }}</div>
      <div class="designer-grid">
        <div>
          <div class="panel-title" style="font-size: 15px">字段定义（key 唯一 · 映射白名单校验）</div>
          <div class="actions-row" style="margin-bottom: 10px">
            <el-select v-model="fieldTypeToAdd" size="small" style="width: 170px">
              <el-option v-for="t in FORM_FIELD_TYPES" :key="t.value" :label="t.label" :value="t.value" />
            </el-select>
            <el-button size="small" data-test="add-field-btn" @click="addField">+ 添加字段</el-button>
          </div>
          <div v-for="(f, idx) in designFields" :key="idx" class="field-card">
            <div class="actions-row" style="justify-content: space-between; margin-bottom: 6px">
              <strong>字段 {{ idx + 1 }}</strong>
              <div class="actions-row" style="gap: 4px">
                <el-button size="small" link :disabled="idx === 0" @click="moveField(idx, -1)">上移</el-button>
                <el-button size="small" link :disabled="idx === designFields.length - 1" @click="moveField(idx, 1)">下移</el-button>
                <el-button size="small" link type="danger" :disabled="designFields.length <= 1" @click="removeField(idx)">删除</el-button>
              </div>
            </div>
            <div class="fg-two">
              <el-input v-model="f.key" placeholder="字段 key（如 mobile）" size="small" />
              <el-input v-model="f.label" placeholder="字段标题（本地预览）" size="small" />
              <el-select v-model="f.type" size="small">
                <el-option v-for="t in FORM_FIELD_TYPES" :key="t.value" :label="t.label" :value="t.value" />
              </el-select>
              <el-select v-model="f.mapping" size="small" clearable placeholder="CRM 映射">
                <el-option v-for="m in FORM_MAPPINGS" :key="m.value" :label="m.label" :value="m.value" />
              </el-select>
            </div>
            <el-checkbox v-model="f.required" size="small" style="margin-top: 6px">必填</el-checkbox>
          </div>
        </div>

        <div>
          <div class="panel-title" style="font-size: 15px">实时字段预览</div>
          <div class="preview-form">
            <el-form label-position="top" size="small" @submit.prevent>
              <el-form-item v-for="f in designFields" :key="f.key" :label="`${f.label || f.key}${f.required ? ' *' : ''}`">
                <el-input :type="f.type === 'textarea' ? 'textarea' : 'text'" :placeholder="`类型：${f.type}（正式前台按服务端发布字段渲染）`" disabled />
              </el-form-item>
            </el-form>
          </div>
        </div>
      </div>

      <el-divider content-position="left">基础配置与转交规则（白名单内可保存项）</el-divider>
      <el-form label-position="top">
        <div class="fg-three">
          <el-form-item label="表单编码 code（≤48）" required><el-input v-model="designCode" maxlength="48" data-test="form-code-input" /></el-form-item>
          <el-form-item label="表单名称 title（≤120）" required><el-input v-model="designTitle" maxlength="120" data-test="form-title-input" /></el-form-item>
          <el-form-item label="表单类型 kind" required>
            <el-select v-model="designKind" filterable allow-create style="width: 100%">
              <el-option v-for="k in FORM_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" />
            </el-select>
          </el-form-item>
        </div>
        <div class="fg-three">
          <el-form-item label="频率限制 limit（次）"><el-input-number v-model="designLimit" :min="0" :max="100000" style="width: 100%" /></el-form-item>
          <el-form-item label="窗口秒数 window_seconds"><el-input-number v-model="designWindow" :min="1" :max="86400" style="width: 100%" /></el-form-item>
          <el-form-item label="开启验证码 guard.challenge"><el-switch v-model="designChallenge" /></el-form-item>
        </div>
        <el-form-item label="成功提示 success_action.message"><el-input v-model="designMessage" maxlength="200" /></el-form-item>
        <el-form-item label="提交后跳转 success_action.redirect（仅本站相对路径）"><el-input v-model="designRedirect" placeholder="如 /thanks（留空不跳转）" /></el-form-item>
        <el-form-item label="进入 CRM 交接（success_action.to_crm → cms_form.route_crm）">
          <el-switch v-model="designToCrm" data-test="form-to-crm-switch" />
          <div class="muted" style="font-size: 12px">开启：服务端生成线索/交接结果；关闭：原始留资独立保存并直接按 success_action 完成，不建线索。</div>
        </el-form-item>

        <el-alert type="warning" :closable="false" show-icon title="未在 DTO 中提供的配置（禁用待契约补齐，见 B2-FE-G16 / TBD-17）" description="以下控件不会塞进未定义 JSON 键冒充生效：" style="margin: 12px 0" />
        <div class="fg-three">
          <el-form-item label="意向产品 product_id"><el-select disabled placeholder="接口未收（TBD-17）"><el-option label="" value="" /></el-select></el-form-item>
          <el-form-item label="专属分配规则 rule_id"><el-select disabled placeholder="接口未收（TBD-17）"><el-option label="" value="" /></el-select></el-form-item>
          <el-form-item label="通知目标 notify_targets"><el-input disabled placeholder="接口未收（TBD-17）" /></el-form-item>
        </div>
        <el-form-item label="生效起止时间 starts_at / ends_at"><el-input disabled placeholder="接口未收，启用区间互斥由状态机控制（TBD-17）" /></el-form-item>
      </el-form>

      <template #footer>
        <el-button @click="designerOpen = false">取消</el-button>
        <ActionButton rule-id="form.create" label="保存表单草稿版本" test-id="submit-form-design-btn" @click="submitDesigner" />
      </template>
    </el-drawer>

    <el-dialog v-model="sandboxOpen" :title="`表单公开沙盒 · ${sandboxSourceTitle}`" width="640px" style="max-width: calc(100vw - 32px)">
      <PublicFormSandbox :form-id="sandboxFormId" :site-id="sandboxSiteId" />
    </el-dialog>

    <el-drawer v-model="subDetailOpen" title="原始咨询详情（字段权限保护）" size="640px">
      <template v-if="subDetail">
        <div class="actions-row" style="margin-bottom: 12px">
          <StatusPill :value="subDetail.process_state" :label="`处理状态：${enumLabel(subDetail.process_state)}`" />
          <span class="mono muted">request_key：{{ subDetail.request_key }}</span>
        </div>
        <el-alert type="info" :closable="false" show-icon title="原始记录永久保留" description="掩码字段带 [锁] 标识，前端不尝试还原明文；查看完整明文须服务端字段策略为 full 且另行授权。" style="margin-bottom: 14px" />
        <SafeJsonView :value="subDetail.payload" />
        <div v-if="subDetail.error_text" class="field-error-msg" style="margin-top: 10px">失败/判定说明：{{ subDetail.error_text }}</div>
        <el-divider content-position="left">处理动作</el-divider>
        <TransitionActionGroup kind="cms_submission" :row="subDetail" @trigger="startAction('submission', subDetail, $event)" />
        <p v-if="subDetail.process_state === 'pending'" class="muted" style="font-size: 12px; margin-top: 10px">pending 为系统处理中/待处理状态，不提供手工「强制标记成功」按钮。</p>
      </template>
    </el-drawer>

    <el-dialog v-model="actionOpen" :title="`操作确认 · ${actionTarget?.opt.label || ''}`" width="520px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <p class="muted" style="font-size: 13px">
        目标：{{ str(actionTarget?.row, 'title') || str(actionTarget?.row, 'id').slice(0, 8) }} · 动作码 <code class="mono">{{ actionTarget?.opt.act }}</code>
      </p>
      <el-alert
        v-if="actionTarget?.opt.act === 'sm0119-1-a03'"
        type="info"
        :closable="false"
        show-icon
        title="幂等交接保护"
        description="重试前服务端先核对 CRM 回执并沿用原提交号（request_key），不会重复建档。"
        style="margin-bottom: 12px"
      />
      <el-form label-position="top" @submit.prevent="submitAction">
        <el-form-item label="操作原因 / 判定依据（1~500 字）" required>
          <el-input v-model="actionReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="cms-action-reason" />
        </el-form-item>
        <template v-if="actionTarget?.kind === 'inquiry'">
          <el-form-item v-if="actionTarget.opt.act !== 'sm0209-1-a03'" label="关联目标线索 lead_id（确认新建可留空自动建档）">
            <el-select v-model="actionExtra.lead_id" filterable clearable style="width: 100%">
              <el-option v-for="l in leads" :key="str(l, 'id')" :value="str(l, 'id')" :label="`${str(l, 'code')} · ${str(l, 'title')}`" />
            </el-select>
          </el-form-item>
          <el-form-item v-if="actionTarget.opt.act === 'sm0209-1-a02'" label="关联目标客户 customer_id（追加二选一必填）" required>
            <el-select v-model="actionExtra.customer_id" filterable clearable style="width: 100%">
              <el-option v-for="c in customers" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}`" />
            </el-select>
          </el-form-item>
        </template>
      </el-form>
      <template #footer>
        <el-button @click="actionOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!actionReason.trim()" data-test="cms-action-submit" @click="submitAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.designer-grid {
  display: grid;
  grid-template-columns: 1.4fr 1fr;
  gap: 16px;
}
@media (max-width: 800px) {
  .designer-grid {
    grid-template-columns: 1fr;
  }
}
.field-card {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 10px;
  margin-bottom: 8px;
  background: #fafcff;
}
.fg-two {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}
.fg-three {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 12px;
}
.preview-form {
  background: #f5f7fb;
  padding: 14px;
  border-radius: 8px;
  max-height: 560px;
  overflow: auto;
}
</style>
